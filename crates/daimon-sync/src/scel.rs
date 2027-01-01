// SPDX-License-Identifier: Apache-2.0
//! Pure-Rust parser for Sogou `.scel` binary cell dictionary files.
//!
//! Strict bounds checking, zero panics, 32 MiB input cap, outputs normalized
//! `(word, space-separated pinyin, freq)` records compatible with `compiler.rs`.

use crate::compiler::RimeRecord;

const MAX_SCEL_BYTES: usize = 32 * 1024 * 1024;
const SCEL_PY_OFFSET: usize = 0x1540;
const SCEL_WORD_OFFSET: usize = 0x2628;
const SCEL_PY_MAGIC: [u8; 4] = [0x9D, 0x01, 0x00, 0x00];
const MAX_RECORDS: usize = 500_000;

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_utf16le_string(buf: &[u8], off: usize, byte_len: usize) -> Option<String> {
    if byte_len % 2 != 0 {
        return None;
    }
    let slice = buf.get(off..off.checked_add(byte_len)?)?;
    let mut u16s = Vec::with_capacity(slice.len() / 2);
    for chunk in slice.chunks_exact(2) {
        u16s.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }
    let s = String::from_utf16_lossy(&u16s);
    Some(s.trim_matches('\0').trim().to_owned())
}

/// Checks if `bytes` starts with the Sogou `.scel` signature (`0x40 0x15 0x00 0x00`).
pub fn is_scel_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && bytes[0] == 0x40 && bytes[1] == 0x15 && bytes[2] == 0x00 && bytes[3] == 0x00
}

/// Parses a Sogou `.scel` binary buffer into `RimeRecord` entries.
pub fn parse_scel_bytes(bytes: &[u8]) -> Result<Vec<RimeRecord>, String> {
    if bytes.len() > MAX_SCEL_BYTES {
        return Err("scel file exceeds 32 MiB limit".to_owned());
    }
    if !is_scel_magic(bytes) || bytes.len() <= SCEL_WORD_OFFSET {
        return Err("invalid scel header or truncated file".to_owned());
    }
    if bytes.get(SCEL_PY_OFFSET..SCEL_PY_OFFSET + 4) != Some(&SCEL_PY_MAGIC) {
        return Err("invalid scel pinyin table magic".to_owned());
    }

    // 1. Parse pinyin table: [u16 index][u16 byte_len][UTF-16LE syllable]
    let mut py_table: Vec<String> = Vec::new();
    let mut pos = SCEL_PY_OFFSET + 4;
    while pos + 4 <= SCEL_WORD_OFFSET {
        let Some(idx) = read_u16_le(bytes, pos) else {
            break;
        };
        let Some(len) = read_u16_le(bytes, pos + 2) else {
            break;
        };
        pos += 4;
        let blen = len as usize;
        if blen == 0 || pos + blen > SCEL_WORD_OFFSET {
            break;
        }
        let Some(syl) = read_utf16le_string(bytes, pos, blen) else {
            break;
        };
        pos += blen;
        let slot = idx as usize;
        if slot >= py_table.len() {
            if slot > 4096 {
                return Err("scel pinyin index out of bounds".to_owned());
            }
            py_table.resize(slot + 1, String::new());
        }
        py_table[slot] = syl.to_ascii_lowercase();
    }

    // 2. Parse homophone word groups starting at 0x2628.
    let mut records = Vec::new();
    let mut wpos = SCEL_WORD_OFFSET;
    while wpos + 4 <= bytes.len() && records.len() < MAX_RECORDS {
        let Some(same_count) = read_u16_le(bytes, wpos) else {
            break;
        };
        let Some(py_bytes_len) = read_u16_le(bytes, wpos + 2) else {
            break;
        };
        wpos += 4;
        let py_blen = py_bytes_len as usize;
        if py_blen == 0 || py_blen % 2 != 0 || wpos + py_blen > bytes.len() {
            break;
        }
        let mut syls = Vec::with_capacity(py_blen / 2);
        let mut py_valid = true;
        for i in (0..py_blen).step_by(2) {
            let Some(pidx) = read_u16_le(bytes, wpos + i) else {
                py_valid = false;
                break;
            };
            if let Some(s) = py_table.get(pidx as usize).filter(|s| !s.is_empty()) {
                syls.push(s.as_str());
            } else {
                py_valid = false;
                break;
            }
        }
        wpos += py_blen;
        let joined_py = syls.join(" ");

        for _ in 0..same_count {
            if wpos + 2 > bytes.len() {
                return Ok(records);
            }
            let Some(word_blen) = read_u16_le(bytes, wpos) else {
                return Ok(records);
            };
            wpos += 2;
            let wlen = word_blen as usize;
            if wpos + wlen + 2 > bytes.len() {
                return Ok(records);
            }
            let word = read_utf16le_string(bytes, wpos, wlen).unwrap_or_default();
            wpos += wlen;

            let Some(ext_len) = read_u16_le(bytes, wpos) else {
                return Ok(records);
            };
            wpos += 2;
            let ext_usize = ext_len as usize;
            let freq = if ext_usize >= 2 && wpos + 2 <= bytes.len() {
                read_u16_le(bytes, wpos).map(|v| v as i32).unwrap_or(100)
            } else {
                100
            };
            if wpos + ext_usize > bytes.len() {
                return Ok(records);
            }
            wpos += ext_usize;

            if py_valid && !word.is_empty() && !joined_py.is_empty() {
                records.push(RimeRecord {
                    word,
                    pinyin: joined_py.clone(),
                    freq: freq.max(10),
                });
                if records.len() >= MAX_RECORDS {
                    break;
                }
            }
        }
    }

    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_utf16(buf: &mut Vec<u8>, s: &str) {
        for u in s.encode_utf16() {
            buf.extend_from_slice(&u.to_le_bytes());
        }
    }

    #[test]
    fn parses_minimal_valid_scel_and_rejects_corrupt_input() {
        let mut buf = vec![0u8; SCEL_WORD_OFFSET];
        buf[0..4].copy_from_slice(&[0x40, 0x15, 0x00, 0x00]);
        buf[4] = 0x44;
        buf[SCEL_PY_OFFSET..SCEL_PY_OFFSET + 4].copy_from_slice(&SCEL_PY_MAGIC);

        let mut p = SCEL_PY_OFFSET + 4;
        for (idx, syl) in [(0u16, "ni"), (1u16, "hao")] {
            let mut sbytes = Vec::new();
            push_utf16(&mut sbytes, syl);
            buf[p..p + 2].copy_from_slice(&idx.to_le_bytes());
            buf[p + 2..p + 4].copy_from_slice(&(sbytes.len() as u16).to_le_bytes());
            buf[p + 4..p + 4 + sbytes.len()].copy_from_slice(&sbytes);
            p += 4 + sbytes.len();
        }

        // One group: same_count = 1, pinyin = [0, 1], word = "你好", ext_len = 10, freq = 321
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        let mut wbytes = Vec::new();
        push_utf16(&mut wbytes, "你好");
        buf.extend_from_slice(&(wbytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(&wbytes);
        buf.extend_from_slice(&10u16.to_le_bytes());
        buf.extend_from_slice(&321u16.to_le_bytes());
        buf.extend_from_slice(&[0u8; 8]);

        let recs = parse_scel_bytes(&buf).expect("valid scel");
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].word, "你好");
        assert_eq!(recs[0].pinyin, "ni hao");
        assert_eq!(recs[0].freq, 321);

        assert!(parse_scel_bytes(b"not a scel file").is_err());
        assert!(parse_scel_bytes(&buf[..100]).is_err());
    }
}
