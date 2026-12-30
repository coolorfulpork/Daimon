use crate::guids::IPC_PROTOCOL_VERSION;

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcResponse {
    Ack(DaemonAck),
    Action(KeyAction),
    Ok,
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

const TAG_RESP_ACK: u8 = 0x81;
const TAG_RESP_ACTION_PASS: u8 = 0x82;
const TAG_RESP_ACTION_CONSUME: u8 = 0x83;
const TAG_RESP_OK: u8 = 0x84;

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

impl IpcRequest {
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(16);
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
        let mut buf = Vec::with_capacity(16);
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
                match commit_text {
                    Some(text) => {
                        buf.push(1);
                        let bytes = text.as_bytes();
                        buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                        buf.extend_from_slice(bytes);
                    }
                    None => buf.push(0),
                }
            }
            Self::Ok => buf.push(TAG_RESP_OK),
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
                let has_text = cursor.read_bool()?;
                let commit_text = if has_text {
                    let len = cursor.read_u32()? as usize;
                    let raw = cursor.read_slice(len)?;
                    let s = std::str::from_utf8(raw).map_err(|_| DecodeError::InvalidUtf8)?;
                    Some(s.to_owned())
                } else {
                    None
                };
                Self::Action(KeyAction::Consumed { commit_text })
            }
            TAG_RESP_OK => Self::Ok,
            _ => return Err(DecodeError::InvalidTag(tag)),
        };
        cursor.finish()?;
        Ok(msg)
    }

    pub fn encode_framed(&self) -> Result<Vec<u8>, DecodeError> {
        encode_frame(&self.encode())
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

    #[test]
    fn request_hello_roundtrip() {
        let req = IpcRequest::Hello(ClientHello::new(12345, true, true));
        let framed = req.encode_framed().unwrap();
        let (payload, consumed) = decode_frame(&framed).unwrap();
        assert_eq!(consumed, framed.len());
        assert_eq!(IpcRequest::decode(payload).unwrap(), req);
    }

    #[test]
    fn request_key_and_focus_roundtrip() {
        let key_req = IpcRequest::Key(KeyEvent {
            virtual_key: 0x41,
            scan_code: 0x1E,
            modifiers: 0b0010,
            is_key_up: false,
        });
        assert_eq!(IpcRequest::decode(&key_req.encode()).unwrap(), key_req);

        let focus_req = IpcRequest::FocusChanged {
            has_focus: true,
            is_password: true,
        };
        assert_eq!(IpcRequest::decode(&focus_req.encode()).unwrap(), focus_req);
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
        assert_eq!(IpcResponse::decode(&ok.encode()).unwrap(), ok);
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
