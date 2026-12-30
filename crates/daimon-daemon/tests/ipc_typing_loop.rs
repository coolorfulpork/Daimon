// SPDX-License-Identifier: Apache-2.0
//! End-to-end integration tests driving `daimon-daemon --headless` over real
//! Win32 Named Pipes.

use daimon_ipc::guids::IPC_PROTOCOL_VERSION;
use daimon_ipc::protocol::{
    ClientHello, InputMode, IpcRequest, IpcResponse, KeyEvent, MAX_FRAME_LEN,
};
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};

static TEST_NONCE: AtomicU64 = AtomicU64::new(0);

struct ChildGuard {
    child: Child,
    data_dir: PathBuf,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.data_dir);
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
                    FILE_ATTRIBUTE_NORMAL | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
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

fn spawn_test_daemon() -> (String, ChildGuard) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = TEST_NONCE.fetch_add(1, Ordering::Relaxed);
    let pipe_name = format!(
        r"\\.\pipe\DaimonImeTest_{}_{}_{}",
        std::process::id(),
        ts,
        seq
    );
    let data_dir = std::env::temp_dir().join(format!(
        "daimon_ipc_test_{}_{}_{}",
        std::process::id(),
        ts,
        seq
    ));

    let bin = env!("CARGO_BIN_EXE_daimon-daemon");
    let child = Command::new(bin)
        .args([
            "--headless",
            "--offline-only",
            "--data-dir",
            data_dir.to_str().unwrap(),
            "--pipe-name",
            &pipe_name,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn daimon-daemon");

    (pipe_name, ChildGuard { child, data_dir })
}

fn type_ascii(client: &PipeClient, text: &str) -> Option<IpcResponse> {
    let mut last_resp = None;
    for ch in text.chars() {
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
    last_resp
}

#[test]
fn headless_pipe_typing_loop_commits_nihao_and_handles_uiless_and_reset() {
    let (pipe_name, _guard) = spawn_test_daemon();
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
    let last_resp = type_ascii(&client, "nihao");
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
            assert_eq!(comp.preedit.replace('\'', ""), "nihao");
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

    // UiLessVisibility toggle must succeed cleanly.
    assert_eq!(
        client.send(&IpcRequest::UiLessVisibility {
            host_renders_ui: true
        }),
        IpcResponse::Ok
    );
    assert_eq!(
        client.send(&IpcRequest::UiLessVisibility {
            host_renders_ui: false
        }),
        IpcResponse::Ok
    );

    // ReloadSnapshot acknowledges cleanly (deferred to M4 hot-swap).
    assert_eq!(
        client.send(&IpcRequest::ReloadSnapshot {
            path: r"D:\DaimonData\dict.ddict".to_owned()
        }),
        IpcResponse::Ok
    );

    // Reset must clear active preedit so Space passes through afterwards.
    let _ = type_ascii(&client, "ni");
    assert_eq!(client.send(&IpcRequest::Reset), IpcResponse::Ok);
    let space_after_reset = client.send(&IpcRequest::Key(KeyEvent {
        virtual_key: 0x20,
        scan_code: 0x39,
        modifiers: 0,
        is_key_up: false,
    }));
    assert_eq!(
        space_after_reset,
        IpcResponse::StateUpdate {
            consume: false,
            commit_text: None,
            composition: None,
            mode: InputMode::Chinese,
        }
    );
}

#[test]
fn multi_client_inactive_disconnect_does_not_disrupt_active_client() {
    let (pipe_name, _guard) = spawn_test_daemon();

    // Foreground active client A connects, takes focus, and starts composing "ni".
    let client_a = PipeClient::connect_with_retry(&pipe_name, Duration::from_secs(3));
    let ack_a = client_a.send(&IpcRequest::Hello(ClientHello::new(
        std::process::id(),
        false,
        false,
    )));
    assert!(matches!(ack_a, IpcResponse::Ack(d) if d.accepted));
    assert_eq!(
        client_a.send(&IpcRequest::FocusChanged {
            has_focus: true,
            is_password: false,
        }),
        IpcResponse::Ok
    );
    let _ = type_ascii(&client_a, "ni");

    // Background inactive client B connects concurrently and disconnects.
    {
        let client_b = PipeClient::connect_with_retry(&pipe_name, Duration::from_secs(3));
        let ack_b = client_b.send(&IpcRequest::Hello(ClientHello::new(
            std::process::id(),
            false,
            false,
        )));
        assert!(matches!(ack_b, IpcResponse::Ack(d) if d.accepted));
        assert_eq!(
            client_b.send(&IpcRequest::FocusChanged {
                has_focus: false,
                is_password: false,
            }),
            IpcResponse::Ok
        );
        assert_eq!(client_b.send(&IpcRequest::Reset), IpcResponse::Ok);
    }

    // Give the daemon worker thread a brief window to observe client B's disconnect.
    std::thread::sleep(Duration::from_millis(50));

    // Active client A finishes typing "hao" + Space and commits "你好" intact.
    let resp = type_ascii(&client_a, "hao").expect("typing hao");
    match resp {
        IpcResponse::StateUpdate {
            consume,
            composition: Some(comp),
            ..
        } => {
            assert!(consume);
            assert_eq!(comp.preedit.replace('\'', ""), "nihao");
            assert_eq!(comp.candidates[0].text, "你好");
        }
        other => panic!("active client state corrupted after inactive disconnect: {other:?}"),
    }

    let commit = client_a.send(&IpcRequest::Key(KeyEvent {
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

#[test]
fn pipe_commit_persists_habits_dat_to_data_dir_on_disconnect() {
    let (pipe_name, guard) = spawn_test_daemon();
    let habits_path = guard.data_dir.join("habits.dat");
    assert!(!habits_path.exists());

    {
        let client = PipeClient::connect_with_retry(&pipe_name, Duration::from_secs(3));
        let ack = client.send(&IpcRequest::Hello(ClientHello::new(
            std::process::id(),
            false,
            false,
        )));
        assert!(matches!(ack, IpcResponse::Ack(d) if d.accepted));

        let _ = type_ascii(&client, "nihao");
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
        // Client disconnects when dropped here, triggering immediate dirty habit flush.
    }

    let deadline = Instant::now() + Duration::from_secs(3);
    while !habits_path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }

    assert!(
        habits_path.exists(),
        "expected habits.dat to be persisted at {}",
        habits_path.display()
    );
    let content = fs::read_to_string(&habits_path).expect("read habits.dat");
    assert!(
        content.contains("DMNHABIT1"),
        "missing habit file header: {content}"
    );
    assert!(
        content.contains("你好"),
        "expected committed phrase in habits.dat: {content}"
    );
}
