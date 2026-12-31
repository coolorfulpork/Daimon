// SPDX-License-Identifier: Apache-2.0
//! One-shot BYOK AI HTTP + DPAPI bridge executed via `daimon-sync.exe --aux-stdin`.
//!
//! Isolates `winhttp.dll` and `crypt32.dll` (`CryptUnprotectData`) out of the resident
//! `daimon-daemon.exe` process. Accepts a single bounded TSV request over anonymous
//! `stdin` (never command-line arguments), volatile-zeroizes all secret buffers,
//! enforces strict URL/header/redirect/JSON-depth guards, writes a single TSV result
//! line to `stdout`, and exits immediately.

use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::ptr::null_mut;
use std::sync::atomic::{compiler_fence, Ordering};
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::Security::Cryptography::{
    CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

const MAX_STDIN_BYTES: usize = 64 * 1024;
const MAX_HTTP_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_JSON_DEPTH: usize = 32;

/// Zeroizes a byte slice using volatile writes so the optimizer cannot elide it.
pub fn zeroize_u8_slice(bytes: &mut [u8]) {
    for b in bytes.iter_mut() {
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

/// Zeroizes a UTF-16 slice using volatile writes.
pub fn zeroize_u16_slice(words: &mut [u16]) {
    for w in words.iter_mut() {
        unsafe {
            std::ptr::write_volatile(w, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

struct LocalAllocGuard {
    ptr: *mut c_void,
    zero_len: usize,
}

impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                if self.zero_len > 0 {
                    let slice = std::slice::from_raw_parts_mut(self.ptr as *mut u8, self.zero_len);
                    zeroize_u8_slice(slice);
                }
                let _ = LocalFree(HLOCAL(self.ptr));
            }
        }
    }
}

struct ZeroizingBytes {
    buf: Vec<u8>,
}

impl ZeroizingBytes {
    fn new(buf: Vec<u8>) -> Self {
        Self { buf }
    }

    fn as_str(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.buf)
    }
}

impl Drop for ZeroizingBytes {
    fn drop(&mut self) {
        zeroize_u8_slice(&mut self.buf);
    }
}

struct ZeroizingWideBuf(Vec<u16>);

impl Drop for ZeroizingWideBuf {
    fn drop(&mut self) {
        zeroize_u16_slice(&mut self.0);
    }
}

struct WinHttpHandleGuard(*mut c_void);

impl Drop for WinHttpHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err("invalid hex character".to_owned()),
    }
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, String> {
    let trimmed = hex.trim();
    if trimmed.len() % 2 != 0 {
        return Err("hex string length must be even".to_owned());
    }
    let bytes = trimmed.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        let hi = hex_nibble(bytes[i])?;
        let lo = hex_nibble(bytes[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

fn dpapi_unprotect_hex(hex: &str) -> Result<ZeroizingBytes, String> {
    let trimmed = hex.trim();
    if trimmed.is_empty() {
        return Ok(ZeroizingBytes::new(Vec::new()));
    }
    let ciphertext = decode_hex(trimmed)?;
    let len = u32::try_from(ciphertext.len())
        .map_err(|_| "dpapi_unprotect input exceeds u32::MAX bytes".to_owned())?;

    let mut empty_sentinel = 0u8;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: if ciphertext.is_empty() {
            &mut empty_sentinel as *mut u8
        } else {
            ciphertext.as_ptr() as *mut u8
        },
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("CryptUnprotectData failed: {e}"))?;
    }
    let out_len = out_blob.cbData as usize;
    let _guard = LocalAllocGuard {
        ptr: out_blob.pbData as *mut c_void,
        zero_len: out_len,
    };
    if out_blob.pbData.is_null() || out_len == 0 {
        return Ok(ZeroizingBytes::new(Vec::new()));
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_len) };
    Ok(ZeroizingBytes::new(slice.to_vec()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedUrl {
    is_https: bool,
    host: String,
    port: u16,
    path: String,
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

fn parse_endpoint_url(raw: &str) -> Result<ParsedUrl, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return Err("invalid endpoint URL characters".to_owned());
    }
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("endpoint URL must start with https:// or loopback http://".to_owned());
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err("invalid endpoint URL authority".to_owned());
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let end = stripped
            .find(']')
            .ok_or_else(|| "unterminated IPv6 host".to_owned())?;
        let host_part = &stripped[..end];
        let after = &stripped[end + 1..];
        let port = if let Some(port_str) = after.strip_prefix(':') {
            port_str
                .parse::<u16>()
                .map_err(|_| "invalid endpoint port".to_owned())?
        } else if after.is_empty() {
            if is_https { 443 } else { 80 }
        } else {
            return Err("invalid IPv6 authority".to_owned());
        };
        (host_part.to_owned(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| "invalid endpoint port".to_owned())?;
        (h.to_owned(), port)
    } else {
        (authority.to_owned(), if is_https { 443 } else { 80 })
    };
    if host.is_empty() || port == 0 {
        return Err("invalid host or port".to_owned());
    }
    if !is_https && !is_loopback_host(&host) {
        return Err("plaintext http:// is only allowed for loopback hosts".to_owned());
    }
    Ok(ParsedUrl {
        is_https,
        host,
        port,
        path: path.to_owned(),
    })
}

fn winhttp_post_json(
    url: &ParsedUrl,
    api_key: &str,
    body: &[u8],
    timeout_ms: i32,
) -> Result<(u32, Vec<u8>), i32> {
    let trimmed_key = api_key.trim();
    if trimmed_key.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err(-13);
    }

    let ua = HSTRING::from(format!("DaimonIme/{}", env!("CARGO_PKG_VERSION")));
    let session = unsafe {
        WinHttpOpen(
            &ua,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err(-10);
    }
    let _session_guard = WinHttpHandleGuard(session);

    unsafe {
        let _ = WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
    }

    let host_w = HSTRING::from(url.host.as_str());
    let connect = unsafe { WinHttpConnect(session, &host_w, url.port, 0) };
    if connect.is_null() {
        return Err(-11);
    }
    let _connect_guard = WinHttpHandleGuard(connect);

    let path_w = HSTRING::from(url.path.as_str());
    let flags = if url.is_https {
        WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    let request = unsafe {
        WinHttpOpenRequest(
            connect,
            w!("POST"),
            &path_w,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        )
    };
    if request.is_null() {
        return Err(-12);
    }
    let _request_guard = WinHttpHandleGuard(request);

    // Disable redirects so Bearer tokens are never forwarded to third-party origins.
    let redirect_policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    unsafe {
        let _ = WinHttpSetOption(
            Some(request),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect_policy.to_le_bytes()),
        );
    }

    {
        let mut header_wide: Vec<u16> = "Content-Type: application/json\r\n"
            .encode_utf16()
            .collect();
        if !trimmed_key.is_empty() {
            header_wide.extend("Authorization: Bearer ".encode_utf16());
            header_wide.extend(trimmed_key.encode_utf16());
            header_wide.extend("\r\n".encode_utf16());
        }
        let header_guard = ZeroizingWideBuf(header_wide);
        let added = unsafe {
            WinHttpAddRequestHeaders(
                request,
                &header_guard.0,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            )
        };
        if added.is_err() {
            return Err(-13);
        }
    }

    let body_len = u32::try_from(body.len()).map_err(|_| -14)?;
    let sent = unsafe {
        WinHttpSendRequest(
            request,
            None,
            Some(body.as_ptr() as *const c_void),
            body_len,
            body_len,
            0,
        )
    };
    if sent.is_err() {
        return Err(408);
    }
    if unsafe { WinHttpReceiveResponse(request, null_mut()) }.is_err() {
        return Err(408);
    }

    let mut status_code: u32 = 0;
    let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
    let mut header_index: u32 = 0;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status_code as *mut u32 as *mut c_void),
            &mut status_size,
            &mut header_index,
        )
        .map_err(|_| -15)?;
    }

    let mut response = Vec::new();
    loop {
        let mut available: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(request, &mut available) }.is_err() {
            return Err(-16);
        }
        if available == 0 {
            break;
        }
        let remaining_cap = MAX_HTTP_RESPONSE_BYTES.saturating_sub(response.len());
        if remaining_cap == 0 {
            break;
        }
        let to_read = (available as usize).min(remaining_cap);
        let mut chunk = vec![0u8; to_read];
        let mut bytes_read: u32 = 0;
        if unsafe {
            WinHttpReadData(
                request,
                chunk.as_mut_ptr() as *mut c_void,
                to_read as u32,
                &mut bytes_read,
            )
        }
        .is_err()
        {
            return Err(-17);
        }
        if bytes_read == 0 {
            break;
        }
        response.extend_from_slice(&chunk[..bytes_read as usize]);
    }
    Ok((status_code, response))
}

fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn tsv_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn tsv_unescape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn build_openai_request(model: &str, mode: &str, target_lang: &str, source_text: &str) -> String {
    let system_prompt = if mode == "continuation" {
        "Continue the user's text briefly and naturally. Reply with only the continuation text."
            .to_owned()
    } else {
        format!(
            "Translate the user's text concisely into {}. Reply with only the translated text.",
            target_lang
        )
    };
    format!(
        "{{\"model\":\"{}\",\"temperature\":0.2,\"max_tokens\":96,\"messages\":[\
         {{\"role\":\"system\",\"content\":\"{}\"}},\
         {{\"role\":\"user\",\"content\":\"{}\"}}]}}",
        json_escape(model),
        json_escape(&system_prompt),
        json_escape(source_text),
    )
}

fn parse_openai_response(body: &str) -> Result<String, String> {
    let mut parser = JsonParser::new(body);
    let root = parser.parse_value()?;
    let choices = root
        .get_field("choices")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "missing choices array".to_owned())?;
    let first = choices
        .first()
        .ok_or_else(|| "choices array is empty".to_owned())?;
    let content = first
        .get_field("message")
        .and_then(|m| m.get_field("content"))
        .and_then(JsonValue::as_str)
        .ok_or_else(|| "missing choices[0].message.content".to_owned())?;
    Ok(content.to_owned())
}

enum JsonValue {
    Null,
    Bool,
    Number,
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    fn get_field(&self, key: &str) -> Option<&JsonValue> {
        match self {
            Self::Object(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
            depth: 0,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(JsonValue::String),
            Some(b't') => {
                self.expect_literal(b"true")?;
                Ok(JsonValue::Bool)
            }
            Some(b'f') => {
                self.expect_literal(b"false")?;
                Ok(JsonValue::Bool)
            }
            Some(b'n') => {
                self.expect_literal(b"null")?;
                Ok(JsonValue::Null)
            }
            Some(b'-' | b'0'..=b'9') => {
                self.parse_number()?;
                Ok(JsonValue::Number)
            }
            _ => Err("unexpected JSON token".to_owned()),
        }
    }

    fn expect_literal(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err("invalid JSON literal".to_owned())
        }
    }

    fn enter_depth(&mut self) -> Result<(), String> {
        if self.depth >= MAX_JSON_DEPTH {
            return Err("JSON nesting depth exceeded".to_owned());
        }
        self.depth += 1;
        Ok(())
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.enter_depth()?;
        self.pos += 1;
        self.skip_ws();
        let mut pairs = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Object(pairs));
        }
        let result = (|| {
            loop {
                self.skip_ws();
                if self.peek() != Some(b'"') {
                    return Err("expected string key in JSON object".to_owned());
                }
                let key = self.parse_string()?;
                self.skip_ws();
                if self.peek() != Some(b':') {
                    return Err("expected ':' in JSON object".to_owned());
                }
                self.pos += 1;
                let val = self.parse_value()?;
                pairs.push((key, val));
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b'}') => {
                        self.pos += 1;
                        return Ok(JsonValue::Object(pairs));
                    }
                    _ => return Err("expected ',' or '}' in JSON object".to_owned()),
                }
            }
        })();
        self.depth -= 1;
        result
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.enter_depth()?;
        self.pos += 1;
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Array(items));
        }
        let result = (|| {
            loop {
                let val = self.parse_value()?;
                items.push(val);
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b']') => {
                        self.pos += 1;
                        return Ok(JsonValue::Array(items));
                    }
                    _ => return Err("expected ',' or ']' in JSON array".to_owned()),
                }
            }
        })();
        self.depth -= 1;
        result
    }

    fn parse_number(&mut self) -> Result<(), String> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let start = self.pos;
        while let Some(b) = self.peek() {
            if matches!(b, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err("invalid JSON number".to_owned());
        }
        Ok(())
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err("expected '\"'".to_owned());
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = *self
                        .bytes
                        .get(self.pos)
                        .ok_or_else(|| "truncated JSON escape".to_owned())?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code_unit = self.read_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code_unit) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err("missing low surrogate in JSON string".to_owned());
                                }
                                self.pos += 2;
                                let low = self.read_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("invalid low surrogate in JSON string".to_owned());
                                }
                                let cp = 0x10000
                                    + (((code_unit as u32 - 0xD800) << 10)
                                        | (low as u32 - 0xDC00));
                                let ch = char::from_u32(cp)
                                    .ok_or_else(|| "invalid Unicode scalar".to_owned())?;
                                out.push(ch);
                            } else {
                                let ch = char::from_u32(code_unit as u32)
                                    .ok_or_else(|| "invalid Unicode scalar".to_owned())?;
                                out.push(ch);
                            }
                        }
                        _ => return Err("unsupported JSON escape sequence".to_owned()),
                    }
                }
                0x00..=0x1F => return Err("unescaped control character in JSON string".to_owned()),
                _ => {
                    let rest = std::str::from_utf8(&self.bytes[self.pos..])
                        .map_err(|_| "invalid UTF-8 in JSON string".to_owned())?;
                    let ch = rest
                        .chars()
                        .next()
                        .ok_or_else(|| "unexpected EOF in JSON string".to_owned())?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        Err("unterminated JSON string".to_owned())
    }

    fn read_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "truncated \\uXXXX escape".to_owned())?;
        self.pos += 4;
        let mut val = 0u16;
        for &b in slice {
            let nibble = match b {
                b'0'..=b'9' => (b - b'0') as u16,
                b'a'..=b'f' => (b - b'a' + 10) as u16,
                b'A'..=b'F' => (b - b'A' + 10) as u16,
                _ => return Err("invalid hex digit in \\uXXXX escape".to_owned()),
            };
            val = (val << 4) | nibble;
        }
        Ok(val)
    }
}

/// Reads a single TSV command from `stdin`, executes it, writes a single TSV line to `stdout`.
///
/// Request format (UTF-8, single line, fields separated by `\t`, backslash-escaped):
/// - `test\t<endpoint>\t<model>\t<api_key_dpapi_hex>\t<timeout_ms>`
/// - `aux\t<translation|continuation>\t<endpoint>\t<model>\t<api_key_dpapi_hex>\t<target_lang>\t<source_text>\t<timeout_ms>`
///
/// Response format:
/// - `OK\t<latency_ms>\t<escaped_text>`
/// - `ERR\t<status_or_code>\t<latency_ms>\t<escaped_message>`
pub fn run_aux_stdin() -> i32 {
    let mut raw = Vec::new();
    let mut limited = io::stdin().take((MAX_STDIN_BYTES + 1) as u64);
    if limited.read_to_end(&mut raw).is_err() || raw.len() > MAX_STDIN_BYTES {
        zeroize_u8_slice(&mut raw);
        let _ = writeln!(io::stdout(), "ERR\t-1\t0\tinvalid stdin payload");
        return 1;
    }

    let line = match std::str::from_utf8(&raw) {
        Ok(s) => s.trim_end_matches(['\r', '\n']).to_owned(),
        Err(_) => {
            zeroize_u8_slice(&mut raw);
            let _ = writeln!(io::stdout(), "ERR\t-1\t0\tinvalid utf8 payload");
            return 1;
        }
    };
    zeroize_u8_slice(&mut raw);

    let parts: Vec<&str> = line.split('\t').collect();
    let response = match parts.first().copied() {
        Some("test") if parts.len() >= 5 => {
            let endpoint = tsv_unescape(parts[1]);
            let model = tsv_unescape(parts[2]);
            let key_hex = tsv_unescape(parts[3]);
            let timeout_ms = parts[4].parse::<i32>().unwrap_or(6_000).clamp(500, 15_000);
            handle_test(&endpoint, &model, &key_hex, timeout_ms)
        }
        Some("aux") if parts.len() >= 8 => {
            let mode = parts[1];
            let endpoint = tsv_unescape(parts[2]);
            let model = tsv_unescape(parts[3]);
            let key_hex = tsv_unescape(parts[4]);
            let target_lang = tsv_unescape(parts[5]);
            let source_text = tsv_unescape(parts[6]);
            let timeout_ms = parts[7].parse::<i32>().unwrap_or(4_000).clamp(500, 15_000);
            handle_aux(
                mode,
                &endpoint,
                &model,
                &key_hex,
                &target_lang,
                &source_text,
                timeout_ms,
            )
        }
        _ => "ERR\t-1\t0\tinvalid aux request format".to_owned(),
    };

    let _ = writeln!(io::stdout(), "{response}");
    let _ = io::stdout().flush();
    0
}

fn handle_test(endpoint: &str, model: &str, key_hex: &str, timeout_ms: i32) -> String {
    let ep = endpoint.trim();
    if ep.is_empty() {
        return "ERR\t-2\t0\t请先选择预设或填写 API Endpoint".to_owned();
    }
    let parsed_url = match parse_endpoint_url(ep) {
        Ok(u) => u,
        Err(_) => {
            return "ERR\t-2\t0\tEndpoint 地址无效（须为 https:// 或本机 http://127.0.0.1）"
                .to_owned();
        }
    };
    let is_local = is_loopback_host(&parsed_url.host);
    let decrypted_guard = if !key_hex.trim().is_empty() {
        match dpapi_unprotect_hex(key_hex) {
            Ok(b) => Some(b),
            Err(_) => return "ERR\t-3\t0\tAPI Key 解密失败，请重新粘贴并保存".to_owned(),
        }
    } else {
        None
    };
    let key_str = match decrypted_guard.as_ref() {
        Some(b) => match b.as_str() {
            Ok(s) => s.trim(),
            Err(_) => return "ERR\t-3\t0\tAPI Key 编码异常，请重新粘贴".to_owned(),
        },
        None => "",
    };
    if key_str.is_empty() && !is_local {
        return "ERR\t-3\t0\t请先粘贴对应的 API Key".to_owned();
    }

    let effective_model = if model.trim().is_empty() {
        "gpt-4o-mini"
    } else {
        model.trim()
    };
    let body = format!(
        "{{\"model\":\"{}\",\"messages\":[{{\"role\":\"user\",\"content\":\"ping\"}}],\"max_tokens\":4,\"temperature\":0}}",
        json_escape(effective_model)
    );
    let started = Instant::now();
    let res = winhttp_post_json(&parsed_url, key_str, body.as_bytes(), timeout_ms);
    let latency_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
    drop(decrypted_guard);

    match res {
        Ok((status, resp_body)) if (200..300).contains(&status) => {
            let detail = std::str::from_utf8(&resp_body)
                .ok()
                .and_then(|s| parse_openai_response(s).ok())
                .map(|_| format!("连接成功 ({latency_ms} ms)"))
                .unwrap_or_else(|| format!("连接成功 HTTP {status} ({latency_ms} ms)"));
            format!("OK\t{latency_ms}\t{}", tsv_escape(&detail))
        }
        Ok((401, _)) | Ok((403, _)) => format!(
            "ERR\t401\t{latency_ms}\t{}",
            tsv_escape("鉴权失败 (401/403)：API Key 无效或无权限")
        ),
        Ok((404, _)) => format!(
            "ERR\t404\t{latency_ms}\t{}",
            tsv_escape("地址或模型不存在 (404)：请检查 Endpoint / Model")
        ),
        Ok((429, _)) => format!(
            "ERR\t429\t{latency_ms}\t{}",
            tsv_escape("请求被限流或余额不足 (429)")
        ),
        Ok((status, _)) => format!(
            "ERR\t{status}\t{latency_ms}\t{}",
            tsv_escape(&format!("服务端返回异常状态 (HTTP {status})"))
        ),
        Err(code) => format!(
            "ERR\t{code}\t{latency_ms}\t{}",
            tsv_escape("无法连接服务器或请求超时（请检查网络/代理）")
        ),
    }
}

fn handle_aux(
    mode: &str,
    endpoint: &str,
    model: &str,
    key_hex: &str,
    target_lang: &str,
    source_text: &str,
    timeout_ms: i32,
) -> String {
    let parsed_url = match parse_endpoint_url(endpoint) {
        Ok(u) => u,
        Err(_) => return "ERR\t-2\t0\tinvalid endpoint".to_owned(),
    };
    let is_local = is_loopback_host(&parsed_url.host);
    let decrypted_guard = if key_hex.trim().is_empty() && is_local {
        None
    } else {
        match dpapi_unprotect_hex(key_hex) {
            Ok(b) => Some(b),
            Err(_) => return "ERR\t-3\t0\tdecrypt failed".to_owned(),
        }
    };
    let key_str = match decrypted_guard.as_ref() {
        Some(g) => match g.as_str() {
            Ok(s) => {
                let t = s.trim();
                if t.is_empty() && !is_local {
                    return "ERR\t-3\t0\tempty key".to_owned();
                }
                t
            }
            Err(_) => return "ERR\t-3\t0\tinvalid key encoding".to_owned(),
        },
        None => "",
    };
    let effective_model = if model.trim().is_empty() {
        "gpt-4o-mini"
    } else {
        model.trim()
    };
    let body = build_openai_request(effective_model, mode, target_lang, source_text);
    let started = Instant::now();
    let res = winhttp_post_json(&parsed_url, key_str, body.as_bytes(), timeout_ms);
    let latency_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
    drop(decrypted_guard);

    match res {
        Ok((status, resp_body)) if (200..300).contains(&status) => {
            let Ok(body_str) = std::str::from_utf8(&resp_body) else {
                return format!("ERR\t-4\t{latency_ms}\tinvalid utf8");
            };
            let Ok(content) = parse_openai_response(body_str) else {
                return format!("ERR\t-5\t{latency_ms}\tparse error");
            };
            let trimmed = content.trim();
            if trimmed.is_empty() {
                return format!("ERR\t-5\t{latency_ms}\tempty content");
            }
            format!("OK\t{latency_ms}\t{}", tsv_escape(trimmed))
        }
        Ok((status, _)) => format!("ERR\t{status}\t{latency_ms}\thttp {status}"),
        Err(code) => format!("ERR\t{code}\t{latency_ms}\trequest failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_parser_rejects_deep_nesting_without_stack_overflow() {
        let mut s = String::new();
        for _ in 0..1000 {
            s.push('[');
        }
        for _ in 0..1000 {
            s.push(']');
        }
        let mut parser = JsonParser::new(&s);
        assert!(parser.parse_value().is_err());
    }

    #[test]
    fn url_parser_rejects_userinfo_at_sign() {
        assert!(parse_endpoint_url("https://user@api.openai.com/v1/chat/completions").is_err());
        assert!(parse_endpoint_url("http://127.0.0.1@evil.example/v1").is_err());
        assert!(parse_endpoint_url("https://api.openai.com/v1/chat/completions").is_ok());
    }

    #[test]
    fn tsv_escape_roundtrip() {
        let sample = "你好\t世界\n第二行\\末尾\r!";
        assert_eq!(tsv_unescape(&tsv_escape(sample)), sample);
    }
}
