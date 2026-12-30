// SPDX-License-Identifier: Apache-2.0
//! End-to-end integration test driving `daimon-daemon --headless` over a real
//! Win32 Named Pipe.

use daimon_ipc::guids::IPC_PROTOCOL_VERSION;
use daimon_ipc::protocol::{
    ClientHello, InputMode, IpcRequest, IpcResponse, KeyEvent, MAX_FRAME_LEN,
};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_SHARE_NONE, OPEN_EXISTING,
};

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct PipeClient(HANDLE);

impl PipeClient {
    fn connect_with_retry(pipe_name: &str, timeout: Duration) -> Self {
        let name_w = HSTRING::from(pipe_name);
        let deadline = Instant::now() + timeout;
        loop {
            let res = unsafe {
                CreateFileW(
                    &name_w,
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    Default::default(),
                    HANDLE::default(),
                )
            };
            if let Ok(h) = res {
                return Self(h);
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting to connect to {pipe_name}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn send(&self, req: &IpcRequest) -> IpcResponse {
        let framed = req.encode_framed().expect("encode request");
        let mut remaining = framed.as_slice();
        while !remaining.is_empty() {
            let mut written = 0u32;
            unsafe { WriteFile(self.0, Some(remaining), Some(&mut written), None) }
                .expect("WriteFile");
            assert!(written > 0);
            remaining = &remaining[written as usize..];
        }

        let mut header = [0u8; 4];
        self.read_exact(&mut header);
        let len = u32::from_le_bytes(header) as usize;
        assert!(len <= MAX_FRAME_LEN);
        let mut payload = vec![0u8; len];
        if len > 0 {
            self.read_exact(&mut payload);
        }
        IpcResponse::decode(&payload).expect("decode response")
    }

    fn read_exact(&self, mut buf: &mut [u8]) {
        while !buf.is_empty() {
            let mut read = 0u32;
            unsafe { ReadFile(self.0, Some(buf), Some(&mut read), None) }.expect("ReadFile");
            assert!(read > 0);
            buf = &mut buf[read as usize..];
        }
    }
}

impl Drop for PipeClient {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[test]
fn headless_pipe_typing_loop_commits_nihao() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let pipe_name = format!(r"\\.\pipe\DaimonImeTest_{}_{}", std::process::id(), nonce);

    let bin = env!("CARGO_BIN_EXE_daimon-daemon");
    let child = Command::new(bin)
        .args(["--headless", "--pipe-name", &pipe_name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn daimon-daemon");
    let _guard = ChildGuard(child);

    let client = PipeClient::connect_with_retry(&pipe_name, Duration::from_secs(3));

    // Handshake.
    let ack = client.send(&IpcRequest::Hello(ClientHello::new(
        std::process::id(),
        false,
        false,
    )));
    match ack {
        IpcResponse::Ack(d) => {
            assert_eq!(d.protocol_version, IPC_PROTOCOL_VERSION);
            assert!(d.accepted);
            assert_eq!(d.initial_mode, InputMode::Chinese);
        }
        other => panic!("expected Ack, got {other:?}"),
    }

    // Type "nihao".
    let mut last_resp = None;
    for ch in ['n', 'i', 'h', 'a', 'o'] {
        let vk = ch.to_ascii_uppercase() as u16;
        last_resp = Some(client.send(&IpcRequest::Key(KeyEvent {
            virtual_key: vk,
            scan_code: 0,
            modifiers: 0,
            is_key_up: false,
        })));
        let _ = client.send(&IpcRequest::Key(KeyEvent {
            virtual_key: vk,
            scan_code: 0,
            modifiers: 0,
            is_key_up: true,
        }));
    }

    match last_resp.unwrap() {
        IpcResponse::StateUpdate {
            consume,
            commit_text,
            composition: Some(comp),
            mode,
        } => {
            assert!(consume);
            assert_eq!(commit_text, None);
            assert_eq!(mode, InputMode::Chinese);
            assert_eq!(comp.preedit, "nihao");
            assert_eq!(comp.candidates[0].text, "你好");
        }
        other => panic!("unexpected state after typing nihao: {other:?}"),
    }

    // Press Space to commit.
    let commit = client.send(&IpcRequest::Key(KeyEvent {
        virtual_key: 0x20,
        scan_code: 0x39,
        modifiers: 0,
        is_key_up: false,
    }));
    assert_eq!(
        commit,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: Some("你好".to_owned()),
            composition: None,
            mode: InputMode::Chinese,
        }
    );
}
