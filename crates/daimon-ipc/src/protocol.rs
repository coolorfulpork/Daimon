use crate::guids::IPC_PROTOCOL_VERSION;

/// Legacy wire protocol versions accepted for seamless in-place upgrades
/// when host apps still hold an older loaded TSF DLL.
pub const IPC_PROTOCOL_VERSION_V1: u16 = 1;
pub const IPC_PROTOCOL_VERSION_V3: u16 = 3;

/// Maximum allowed IPC frame payload size (64 KiB) to guard against malformed reads.
pub const MAX_FRAME_LEN: usize = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum InputMode {
    English = 0,
    Chinese = 1,
    GamePassThrough = 2,
}

impl TryFrom<u8> for InputMode {
    type Error = DecodeError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::English),
            1 => Ok(Self::Chinese),
            2 => Ok(Self::GamePassThrough),
            _ => Err(DecodeError::InvalidEnumValue("InputMode", value)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientHello {
    pub protocol_version: u16,
    pub pid: u32,
    pub is_wow64: bool,
    pub uiless_requested: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaemonAck {
    pub protocol_version: u16,
    pub accepted: bool,
    pub initial_mode: InputMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub virtual_key: u16,
    pub scan_code: u16,
    pub modifiers: u8,
    pub is_key_up: bool,
}

/// Modifier bit flags packed into `KeyEvent::modifiers`.
pub mod modifiers {
    pub const SHIFT: u8 = 0b0001;
    pub const CTRL: u8 = 0b0010;
    pub const ALT: u8 = 0b0100;
    pub const CAPS_LOCK: u8 = 0b1000;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaretRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateItem {
    pub text: String,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositionState {
    pub preedit: String,
    pub caret_pos: u16,
    pub candidates: Vec<CandidateItem>,
    pub selected: u16,
    pub page_index: u16,
    pub total_candidates: u16,
    pub page_size: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DaemonStats {
    pub uptime_secs: u64,
    pub working_set_kb: u64,
    pub avg_key_latency_us: u32,
    pub dict_entries: u32,
    pub learned_words: u32,
    pub game_profiles: u16,
    pub offline_only: bool,
    pub game_shield_enabled: bool,
    pub custom_snapshot_loaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyAction {
    PassThrough,
    Consumed { commit_text: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcRequest {
    Hello(ClientHello),
    Key(KeyEvent),
    FocusChanged { has_focus: bool, is_password: bool },
    UpdateCaret(CaretRect),
    Reset,
    UiLessVisibility { host_renders_ui: bool },
    ReloadSnapshot { path: String },
    GetStats,
    ReloadConfig,
    TestAiConnection {
        endpoint: String,
        model: String,
        api_key_dpapi_hex: String,
    },
    /// Pure read-only key probe sent by TSF `OnTestKeyDown` / `OnTestKeyUp`.
    /// Never mutates session state, habits, auxiliary slots, or candidate UI.
    TestKey(KeyEvent),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcResponse {
    Ack(DaemonAck),
    Action(KeyAction),
    StateUpdate {
        consume: bool,
        commit_text: Option<String>,
        composition: Option<CompositionState>,
        mode: InputMode,
    },
    Ok,
    Stats(DaemonStats),
    AiTestResult {
        ok: bool,
        latency_ms: u32,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    FrameTooLarge(usize),
    InvalidTag(u8),
    InvalidEnumValue(&'static str, u8),
    InvalidUtf8,
    TrailingBytes(usize),
}

const TAG_REQ_HELLO: u8 = 0x01;
const TAG_REQ_KEY: u8 = 0x02;
const TAG_REQ_FOCUS: u8 = 0x03;
const TAG_REQ_CARET: u8 = 0x04;
const TAG_REQ_RESET: u8 = 0x05;
const TAG_REQ_UILESS_VISIBILITY: u8 = 0x06;
const TAG_REQ_RELOAD_SNAPSHOT: u8 = 0x07;
const TAG_REQ_GET_STATS: u8 = 0x08;
const TAG_REQ_RELOAD_CONFIG: u8 = 0x09;
const TAG_REQ_TEST_AI: u8 = 0x0A;
const TAG_REQ_TEST_KEY: u8 = 0x0B;

const TAG_RESP_ACK: u8 = 0x81;
const TAG_RESP_ACTION_PASS: u8 = 0x82;
const TAG_RESP_ACTION_CONSUME: u8 = 0x83;
const TAG_RESP_OK: u8 = 0x84;
const TAG_RESP_STATE_UPDATE: u8 = 0x85;
const TAG_RESP_STATS: u8 = 0x86;
const TAG_RESP_AI_TEST_RESULT: u8 = 0x87;

pub fn encode_frame(payload: &[u8]) -> Result<Vec<u8>, DecodeError> {
    if payload.len() > MAX_FRAME_LEN {
        return Err(DecodeError::FrameTooLarge(payload.len()));
    }
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(payload);
    Ok(frame)
}

pub fn decode_frame(bytes: &[u8]) -> Result<(&[u8], usize), DecodeError> {
    if bytes.len() < 4 {
        return Err(DecodeError::Truncated);
    }
    let len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if len > MAX_FRAME_LEN {
        return Err(DecodeError::FrameTooLarge(len));
    }
    let total = 4 + len;
    if bytes.len() < total {
        return Err(DecodeError::Truncated);
    }
    Ok((&bytes[4..total], total))
}

fn write_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
}

fn write_opt_str(buf: &mut Vec<u8>, opt: &Option<String>) {
    match opt {
        Some(text) => {
            buf.push(1);
            write_str(buf, text);
        }
        None => buf.push(0),
    }
}

impl IpcRequest {
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(24);
        match self {
            Self::Hello(h) => {
                buf.push(TAG_REQ_HELLO);
                buf.extend_from_slice(&h.protocol_version.to_le_bytes());
                buf.extend_from_slice(&h.pid.to_le_bytes());
                buf.push(u8::from(h.is_wow64));
                buf.push(u8::from(h.uiless_requested));
            }
            Self::Key(k) => {
                buf.push(TAG_REQ_KEY);
                buf.extend_from_slice(&k.virtual_key.to_le_bytes());
                buf.extend_from_slice(&k.scan_code.to_le_bytes());
                buf.push(k.modifiers);
                buf.push(u8::from(k.is_key_up));
            }
            Self::FocusChanged {
                has_focus,
                is_password,
            } => {
                buf.push(TAG_REQ_FOCUS);
                buf.push(u8::from(*has_focus));
                buf.push(u8::from(*is_password));
            }
            Self::UpdateCaret(rect) => {
                buf.push(TAG_REQ_CARET);
                buf.extend_from_slice(&rect.left.to_le_bytes());
                buf.extend_from_slice(&rect.top.to_le_bytes());
                buf.extend_from_slice(&rect.right.to_le_bytes());
                buf.extend_from_slice(&rect.bottom.to_le_bytes());
            }
            Self::Reset => buf.push(TAG_REQ_RESET),
            Self::UiLessVisibility { host_renders_ui } => {
                buf.push(TAG_REQ_UILESS_VISIBILITY);
                buf.push(u8::from(*host_renders_ui));
            }
            Self::ReloadSnapshot { path } => {
                buf.push(TAG_REQ_RELOAD_SNAPSHOT);
                write_str(&mut buf, path);
            }
            Self::GetStats => buf.push(TAG_REQ_GET_STATS),
            Self::ReloadConfig => buf.push(TAG_REQ_RELOAD_CONFIG),
            Self::TestAiConnection {
                endpoint,
                model,
                api_key_dpapi_hex,
            } => {
                buf.push(TAG_REQ_TEST_AI);
                write_str(&mut buf, endpoint);
                write_str(&mut buf, model);
                write_str(&mut buf, api_key_dpapi_hex);
            }
            Self::TestKey(k) => {
                buf.push(TAG_REQ_TEST_KEY);
                buf.extend_from_slice(&k.virtual_key.to_le_bytes());
                buf.extend_from_slice(&k.scan_code.to_le_bytes());
                buf.push(k.modifiers);
                buf.push(u8::from(k.is_key_up));
            }
        }
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut cursor = Cursor::new(bytes);
        let tag = cursor.read_u8()?;
        let msg = match tag {
            TAG_REQ_HELLO => Self::Hello(ClientHello {
                protocol_version: cursor.read_u16()?,
                pid: cursor.read_u32()?,
                is_wow64: cursor.read_bool()?,
                uiless_requested: cursor.read_bool()?,
            }),
            TAG_REQ_KEY => Self::Key(KeyEvent {
                virtual_key: cursor.read_u16()?,
                scan_code: cursor.read_u16()?,
                modifiers: cursor.read_u8()?,
                is_key_up: cursor.read_bool()?,
            }),
            TAG_REQ_FOCUS => Self::FocusChanged {
                has_focus: cursor.read_bool()?,
                is_password: cursor.read_bool()?,
            },
            TAG_REQ_CARET => Self::UpdateCaret(CaretRect {
                left: cursor.read_i32()?,
                top: cursor.read_i32()?,
                right: cursor.read_i32()?,
                bottom: cursor.read_i32()?,
            }),
            TAG_REQ_RESET => Self::Reset,
            TAG_REQ_UILESS_VISIBILITY => Self::UiLessVisibility {
                host_renders_ui: cursor.read_bool()?,
            },
            TAG_REQ_RELOAD_SNAPSHOT => Self::ReloadSnapshot {
                path: cursor.read_string()?,
            },
            TAG_REQ_GET_STATS => Self::GetStats,
            TAG_REQ_RELOAD_CONFIG => Self::ReloadConfig,
            TAG_REQ_TEST_AI => Self::TestAiConnection {
                endpoint: cursor.read_string()?,
                model: cursor.read_string()?,
                api_key_dpapi_hex: cursor.read_string()?,
            },
            TAG_REQ_TEST_KEY => Self::TestKey(KeyEvent {
                virtual_key: cursor.read_u16()?,
                scan_code: cursor.read_u16()?,
                modifiers: cursor.read_u8()?,
                is_key_up: cursor.read_bool()?,
            }),
            _ => return Err(DecodeError::InvalidTag(tag)),
        };
        cursor.finish()?;
        Ok(msg)
    }

    pub fn encode_framed(&self) -> Result<Vec<u8>, DecodeError> {
        encode_frame(&self.encode())
    }
}

impl IpcResponse {
    pub fn encode(&self) -> Vec<u8> {
        self.encode_for_version(IPC_PROTOCOL_VERSION)
    }

    /// Encodes a response using the negotiated client protocol version.
    /// For legacy `v1` TSF DLL clients, `caret_pos` is omitted from `CompositionState`.
    pub fn encode_for_version(&self, protocol_version: u16) -> Vec<u8> {
        let mut buf = Vec::with_capacity(64);
        match self {
            Self::Ack(ack) => {
                buf.push(TAG_RESP_ACK);
                buf.extend_from_slice(&ack.protocol_version.to_le_bytes());
                buf.push(u8::from(ack.accepted));
                buf.push(ack.initial_mode as u8);
            }
            Self::Action(KeyAction::PassThrough) => {
                buf.push(TAG_RESP_ACTION_PASS);
            }
            Self::Action(KeyAction::Consumed { commit_text }) => {
                buf.push(TAG_RESP_ACTION_CONSUME);
                write_opt_str(&mut buf, commit_text);
            }
            Self::StateUpdate {
                consume,
                commit_text,
                composition,
                mode,
            } => {
                buf.push(TAG_RESP_STATE_UPDATE);
                buf.push(u8::from(*consume));
                buf.push(*mode as u8);
                write_opt_str(&mut buf, commit_text);
                match composition {
                    Some(comp) => {
                        buf.push(1);
                        write_str(&mut buf, &comp.preedit);
                        if protocol_version >= 3 {
                            buf.extend_from_slice(&comp.caret_pos.to_le_bytes());
                        }
                        buf.extend_from_slice(&comp.selected.to_le_bytes());
                        buf.extend_from_slice(&comp.page_index.to_le_bytes());
                        buf.extend_from_slice(&comp.total_candidates.to_le_bytes());
                        buf.extend_from_slice(&(comp.candidates.len() as u16).to_le_bytes());
                        for item in &comp.candidates {
                            write_str(&mut buf, &item.text);
                            write_opt_str(&mut buf, &item.comment);
                        }
                        if protocol_version >= 4 {
                            buf.push(comp.page_size.clamp(1, 9));
                        }
                    }
                    None => buf.push(0),
                }
            }
            Self::Ok => buf.push(TAG_RESP_OK),
            Self::Stats(st) => {
                buf.push(TAG_RESP_STATS);
                buf.extend_from_slice(&st.uptime_secs.to_le_bytes());
                buf.extend_from_slice(&st.working_set_kb.to_le_bytes());
                buf.extend_from_slice(&st.avg_key_latency_us.to_le_bytes());
                buf.extend_from_slice(&st.dict_entries.to_le_bytes());
                buf.extend_from_slice(&st.learned_words.to_le_bytes());
                buf.extend_from_slice(&st.game_profiles.to_le_bytes());
                buf.push(u8::from(st.offline_only));
                buf.push(u8::from(st.game_shield_enabled));
                buf.push(u8::from(st.custom_snapshot_loaded));
            }
            Self::AiTestResult {
                ok,
                latency_ms,
                message,
            } => {
                buf.push(TAG_RESP_AI_TEST_RESULT);
                buf.push(u8::from(*ok));
                buf.extend_from_slice(&latency_ms.to_le_bytes());
                write_str(&mut buf, message);
            }
        }
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut cursor = Cursor::new(bytes);
        let tag = cursor.read_u8()?;
        let msg = match tag {
            TAG_RESP_ACK => Self::Ack(DaemonAck {
                protocol_version: cursor.read_u16()?,
                accepted: cursor.read_bool()?,
                initial_mode: InputMode::try_from(cursor.read_u8()?)?,
            }),
            TAG_RESP_ACTION_PASS => Self::Action(KeyAction::PassThrough),
            TAG_RESP_ACTION_CONSUME => {
                let commit_text = cursor.read_opt_string()?;
                Self::Action(KeyAction::Consumed { commit_text })
            }
            TAG_RESP_STATE_UPDATE => {
                let consume = cursor.read_bool()?;
                let mode = InputMode::try_from(cursor.read_u8()?)?;
                let commit_text = cursor.read_opt_string()?;
                let has_comp = cursor.read_bool()?;
                let composition = if has_comp {
                    let preedit = cursor.read_string()?;
                    let caret_pos = cursor.read_u16()?;
                    let selected = cursor.read_u16()?;
                    let page_index = cursor.read_u16()?;
                    let total_candidates = cursor.read_u16()?;
                    let count = cursor.read_u16()? as usize;
                    // Guard against crafted counts forcing multi-MB allocations before bounds checks.
                    let min_item_bytes = 5usize; // 4-byte text len + 1-byte comment flag
                    let safe_cap = count.min(cursor.remaining() / min_item_bytes);
                    let mut candidates = Vec::with_capacity(safe_cap);
                    for _ in 0..count {
                        let text = cursor.read_string()?;
                        let comment = cursor.read_opt_string()?;
                        candidates.push(CandidateItem { text, comment });
                    }
                    let page_size = if cursor.remaining() >= 1 {
                        cursor.read_u8()?.clamp(1, 9)
                    } else {
                        7
                    };
                    Some(CompositionState {
                        preedit,
                        caret_pos,
                        candidates,
                        selected,
                        page_index,
                        total_candidates,
                        page_size,
                    })
                } else {
                    None
                };
                Self::StateUpdate {
                    consume,
                    commit_text,
                    composition,
                    mode,
                }
            }
            TAG_RESP_OK => Self::Ok,
            TAG_RESP_STATS => Self::Stats(DaemonStats {
                uptime_secs: cursor.read_u64()?,
                working_set_kb: cursor.read_u64()?,
                avg_key_latency_us: cursor.read_u32()?,
                dict_entries: cursor.read_u32()?,
                learned_words: cursor.read_u32()?,
                game_profiles: cursor.read_u16()?,
                offline_only: cursor.read_bool()?,
                game_shield_enabled: cursor.read_bool()?,
                custom_snapshot_loaded: cursor.read_bool()?,
            }),
            TAG_RESP_AI_TEST_RESULT => Self::AiTestResult {
                ok: cursor.read_bool()?,
                latency_ms: cursor.read_u32()?,
                message: cursor.read_string()?,
            },
            _ => return Err(DecodeError::InvalidTag(tag)),
        };
        cursor.finish()?;
        Ok(msg)
    }

    pub fn encode_framed(&self) -> Result<Vec<u8>, DecodeError> {
        encode_frame(&self.encode())
    }

    pub fn encode_framed_for_version(&self, protocol_version: u16) -> Result<Vec<u8>, DecodeError> {
        encode_frame(&self.encode_for_version(protocol_version))
    }
}

impl ClientHello {
    pub fn new(pid: u32, is_wow64: bool, uiless_requested: bool) -> Self {
        Self {
            protocol_version: IPC_PROTOCOL_VERSION,
            pid,
            is_wow64,
            uiless_requested,
        }
    }
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_slice(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        let end = self.pos.checked_add(len).ok_or(DecodeError::Truncated)?;
        if end > self.data.len() {
            return Err(DecodeError::Truncated);
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.read_slice(1)?[0])
    }

    fn read_bool(&mut self) -> Result<bool, DecodeError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            v => Err(DecodeError::InvalidEnumValue("bool", v)),
        }
    }

    fn read_u16(&mut self) -> Result<u16, DecodeError> {
        let b = self.read_slice(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, DecodeError> {
        let b = self.read_slice(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_u64(&mut self) -> Result<u64, DecodeError> {
        let b = self.read_slice(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_i32(&mut self) -> Result<i32, DecodeError> {
        let b = self.read_slice(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_string(&mut self) -> Result<String, DecodeError> {
        let len = self.read_u32()? as usize;
        let raw = self.read_slice(len)?;
        std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| DecodeError::InvalidUtf8)
    }

    fn read_opt_string(&mut self) -> Result<Option<String>, DecodeError> {
        if self.read_bool()? {
            Ok(Some(self.read_string()?))
        } else {
            Ok(None)
        }
    }

    fn finish(&self) -> Result<(), DecodeError> {
        let rem = self.data.len() - self.pos;
        if rem != 0 {
            Err(DecodeError::TrailingBytes(rem))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guids::{build_user_pipe_sddl, session_pipe_name};

    #[test]
    fn session_pipe_and_sddl_helpers() {
        assert_eq!(session_pipe_name(2), r"\\.\pipe\DaimonImeIpcV1_S2");
        assert_eq!(
            build_user_pipe_sddl("S-1-5-21-1000"),
            "D:(A;;GRGW;;;S-1-5-21-1000)(A;;GRGW;;;AC)S:(ML;;NW;;;LW)"
        );
    }

    #[test]
    fn request_hello_roundtrip() {
        let req = IpcRequest::Hello(ClientHello::new(12345, true, true));
        let framed = req.encode_framed().unwrap();
        let (payload, consumed) = decode_frame(&framed).unwrap();
        assert_eq!(consumed, framed.len());
        assert_eq!(IpcRequest::decode(payload).unwrap(), req);
    }

    #[test]
    fn request_key_focus_caret_and_reset_roundtrip() {
        let test_key_req = IpcRequest::TestKey(KeyEvent {
            virtual_key: 0x4E,
            scan_code: 0x31,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        });
        assert_eq!(IpcRequest::decode(&test_key_req.encode()).unwrap(), test_key_req);

        let key_req = IpcRequest::Key(KeyEvent {
            virtual_key: 0x41,
            scan_code: 0x1E,
            modifiers: modifiers::SHIFT | modifiers::CTRL,
            is_key_up: false,
        });
        assert_eq!(IpcRequest::decode(&key_req.encode()).unwrap(), key_req);

        let focus_req = IpcRequest::FocusChanged {
            has_focus: true,
            is_password: true,
        };
        assert_eq!(IpcRequest::decode(&focus_req.encode()).unwrap(), focus_req);

        let caret_req = IpcRequest::UpdateCaret(CaretRect {
            left: 120,
            top: 340,
            right: 122,
            bottom: 364,
        });
        assert_eq!(IpcRequest::decode(&caret_req.encode()).unwrap(), caret_req);

        assert_eq!(
            IpcRequest::decode(&IpcRequest::Reset.encode()).unwrap(),
            IpcRequest::Reset
        );
    }

    #[test]
    fn request_uiless_and_reload_roundtrip() {
        let uiless = IpcRequest::UiLessVisibility {
            host_renders_ui: true,
        };
        assert_eq!(IpcRequest::decode(&uiless.encode()).unwrap(), uiless);

        let reload = IpcRequest::ReloadSnapshot {
            path: r"D:\DaimonData\dict.ddict".to_owned(),
        };
        let framed = reload.encode_framed().unwrap();
        let (payload, consumed) = decode_frame(&framed).unwrap();
        assert_eq!(consumed, framed.len());
        assert_eq!(IpcRequest::decode(payload).unwrap(), reload);
    }

    #[test]
    fn get_stats_and_stats_response_roundtrip() {
        assert_eq!(
            IpcRequest::decode(&IpcRequest::GetStats.encode()).unwrap(),
            IpcRequest::GetStats
        );
        let resp = IpcResponse::Stats(DaemonStats {
            uptime_secs: 3605,
            working_set_kb: 12_840,
            avg_key_latency_us: 420,
            dict_entries: 12_345,
            learned_words: 88,
            game_profiles: 16,
            offline_only: true,
            game_shield_enabled: true,
            custom_snapshot_loaded: true,
        });
        let framed = resp.encode_framed().unwrap();
        let (payload, consumed) = decode_frame(&framed).unwrap();
        assert_eq!(consumed, framed.len());
        assert_eq!(IpcResponse::decode(payload).unwrap(), resp);
    }

    #[test]
    fn response_state_update_roundtrip() {
        let resp = IpcResponse::StateUpdate {
            consume: true,
            commit_text: Some("你好".to_owned()),
            composition: Some(CompositionState {
                preedit: "zhongwen".to_owned(),
                caret_pos: 5,
                candidates: vec![
                    CandidateItem {
                        text: "中文".to_owned(),
                        comment: None,
                    },
                    CandidateItem {
                        text: "重温".to_owned(),
                        comment: Some("alt".to_owned()),
                    },
                ],
                selected: 0,
                page_index: 0,
                total_candidates: 2,
                page_size: 7,
            }),
            mode: InputMode::Chinese,
        };
        let framed = resp.encode_framed().unwrap();
        let (payload, consumed) = decode_frame(&framed).unwrap();
        assert_eq!(consumed, framed.len());
        assert_eq!(IpcResponse::decode(payload).unwrap(), resp);

        let empty_state = IpcResponse::StateUpdate {
            consume: false,
            commit_text: None,
            composition: None,
            mode: InputMode::GamePassThrough,
        };
        assert_eq!(
            IpcResponse::decode(&empty_state.encode()).unwrap(),
            empty_state
        );
    }

    #[test]
    fn response_roundtrip_with_utf8_commit() {
        let ack = IpcResponse::Ack(DaemonAck {
            protocol_version: IPC_PROTOCOL_VERSION,
            accepted: true,
            initial_mode: InputMode::GamePassThrough,
        });
        assert_eq!(IpcResponse::decode(&ack.encode()).unwrap(), ack);

        let commit = IpcResponse::Action(KeyAction::Consumed {
            commit_text: Some("你好世界".to_owned()),
        });
        let framed = commit.encode_framed().unwrap();
        let (payload, consumed) = decode_frame(&framed).unwrap();
        assert_eq!(consumed, framed.len());
        assert_eq!(IpcResponse::decode(payload).unwrap(), commit);

        let pass = IpcResponse::Action(KeyAction::PassThrough);
        assert_eq!(IpcResponse::decode(&pass.encode()).unwrap(), pass);

        let ok = IpcResponse::Ok;
        assert_eq!(
            IpcResponse::decode(&ok.encode()).unwrap(),
            ok
        );

        let reload_cfg = IpcRequest::ReloadConfig;
        assert_eq!(
            IpcRequest::decode(&reload_cfg.encode()).unwrap(),
            reload_cfg
        );

        let test_ai = IpcRequest::TestAiConnection {
            endpoint: "https://api.deepseek.com/v1/chat/completions".to_owned(),
            model: "deepseek-chat".to_owned(),
            api_key_dpapi_hex: "deadbeef".to_owned(),
        };
        assert_eq!(IpcRequest::decode(&test_ai.encode()).unwrap(), test_ai);

        let ai_res = IpcResponse::AiTestResult {
            ok: true,
            latency_ms: 218,
            message: "ok".to_owned(),
        };
        assert_eq!(IpcResponse::decode(&ai_res.encode()).unwrap(), ai_res);

        // Legacy v1 wire format omits the 2-byte `caret_pos` field in CompositionState.
        let state_msg = IpcResponse::StateUpdate {
            consume: true,
            commit_text: None,
            composition: Some(CompositionState {
                preedit: "nihao".to_owned(),
                caret_pos: 5,
                candidates: vec![CandidateItem {
                    text: "你好".to_owned(),
                    comment: None,
                }],
                selected: 0,
                page_index: 0,
                total_candidates: 1,
                page_size: 7,
            }),
            mode: InputMode::Chinese,
        };
        assert_eq!(
            state_msg.encode_for_version(IPC_PROTOCOL_VERSION_V1).len() + 3,
            state_msg.encode_for_version(IPC_PROTOCOL_VERSION).len()
        );
        assert_eq!(
            state_msg.encode_for_version(IPC_PROTOCOL_VERSION_V3).len() + 1,
            state_msg.encode_for_version(IPC_PROTOCOL_VERSION).len()
        );
    }

    #[test]
    fn rejects_truncated_and_oversized_frames() {
        assert_eq!(decode_frame(&[1, 0]), Err(DecodeError::Truncated));
        let huge = (MAX_FRAME_LEN as u32 + 1).to_le_bytes();
        assert_eq!(
            decode_frame(&huge),
            Err(DecodeError::FrameTooLarge(MAX_FRAME_LEN + 1))
        );
    }
}
