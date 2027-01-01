// SPDX-License-Identifier: Apache-2.0
//! End-to-end integration tests driving `daimon-daemon --headless` over real
//! Win32 Named Pipes.

use daimon_engine::CompiledDict;
use daimon_ipc::guids::IPC_PROTOCOL_VERSION;
use daimon_ipc::protocol::{
    ClientHello, InputMode, IpcRequest, IpcResponse, KeyEvent, MAX_FRAME_LEN,
};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, LocalFree, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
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
    spawn_test_daemon_with_setup(true, |_| {})
}

fn spawn_test_daemon_with_setup<F>(offline_only: bool, setup: F) -> (String, ChildGuard)
where
    F: FnOnce(&Path),
{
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
    fs::create_dir_all(&data_dir).expect("create test data_dir");
    setup(&data_dir);

    let bin = env!("CARGO_BIN_EXE_daimon-daemon");
    let mut cmd = Command::new(bin);
    cmd.arg("--headless");
    if offline_only {
        cmd.arg("--offline-only");
    }
    cmd.args([
        "--data-dir",
        data_dir.to_str().unwrap(),
        "--pipe-name",
        &pipe_name,
    ]);
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn daimon-daemon");

    (pipe_name, ChildGuard { child, data_dir })
}

fn dpapi_encrypt_hex_for_test(plaintext: &[u8]) -> String {
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plaintext.len() as u32,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .expect("CryptProtectData");
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(slice.len() * 2);
    for &b in slice {
        hex.push(HEX[(b >> 4) as usize] as char);
        hex.push(HEX[(b & 0x0F) as usize] as char);
    }
    unsafe {
        let _ = LocalFree(HLOCAL(out_blob.pbData as *mut std::ffi::c_void));
    }
    hex
}

fn send_key(client: &PipeClient, vk: u16, modifiers: u8) -> IpcResponse {
    let down = client.send(&IpcRequest::Key(KeyEvent {
        virtual_key: vk,
        scan_code: 0,
        modifiers,
        is_key_up: false,
    }));
    let _ = client.send(&IpcRequest::Key(KeyEvent {
        virtual_key: vk,
        scan_code: 0,
        modifiers,
        is_key_up: true,
    }));
    down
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

    // Verify `TestKey` is purely read-only: 3x TestKey('n') + 1x Key('n') yields "n" (never "nn").
    let key_n = KeyEvent {
        virtual_key: b'N' as u16,
        scan_code: 0x31,
        modifiers: 0,
        is_key_up: false,
    };
    for _ in 0..3 {
        let tk = client.send(&IpcRequest::TestKey(key_n));
        assert!(matches!(
            tk,
            IpcResponse::Action(daimon_ipc::protocol::KeyAction::Consumed { commit_text: None })
        ));
    }
    let resp_n = client.send(&IpcRequest::Key(key_n));
    match resp_n {
        IpcResponse::StateUpdate {
            consume: true,
            composition: Some(comp),
            ..
        } => assert_eq!(comp.preedit, "n"),
        other => panic!("unexpected response after TestKey probes: {other:?}"),
    }
    let _ = client.send(&IpcRequest::Reset);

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

#[test]
fn get_stats_returns_valid_runtime_telemetry() {
    let (pipe_name, _guard) = spawn_test_daemon_with_setup(true, |dir| {
        let games_src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("installer")
            .join("games.toml");
        fs::copy(&games_src, dir.join("games.toml")).expect("copy games.toml");
    });
    let client = PipeClient::connect_with_retry(&pipe_name, Duration::from_secs(3));
    let ack = client.send(&IpcRequest::Hello(ClientHello::new(
        std::process::id(),
        false,
        false,
    )));
    assert!(matches!(ack, IpcResponse::Ack(d) if d.accepted));

    // Type a few keys to populate latency telemetry.
    let _ = type_ascii(&client, "ni");
    assert_eq!(client.send(&IpcRequest::Reset), IpcResponse::Ok);

    match client.send(&IpcRequest::GetStats) {
        IpcResponse::Stats(st) => {
            assert!(st.working_set_kb > 0, "expected positive working set KB");
            assert!(st.dict_entries > 0, "expected non-empty starter dictionary");
            assert!(st.game_profiles > 0, "expected loaded game profiles");
            assert!(st.offline_only);
            assert!(st.game_shield_enabled);
            assert!(!st.custom_snapshot_loaded);
        }
        other => panic!("expected IpcResponse::Stats, got {other:?}"),
    }
}

#[test]
fn reload_snapshot_hot_swaps_ddict_and_commits_custom_phrase_over_pipe() {
    let (pipe_name, guard) = spawn_test_daemon();
    let client = PipeClient::connect_with_retry(&pipe_name, Duration::from_secs(3));
    let ack = client.send(&IpcRequest::Hello(ClientHello::new(
        std::process::id(),
        false,
        false,
    )));
    assert!(matches!(ack, IpcResponse::Ack(d) if d.accepted));

    // Compile a custom .ddict snapshot containing a unique phrase.
    let custom_rime = "量子星图\tliang zi xing tu\t99999\n";
    let ddict_bytes = CompiledDict::compile_rime_text(custom_rime).expect("compile custom ddict");
    let custom_path = guard.data_dir.join("custom_hot.ddict");
    CompiledDict::write_atomic(&custom_path, &ddict_bytes).expect("write custom ddict");

    // Hot-reload via IPC ReloadSnapshot.
    assert_eq!(
        client.send(&IpcRequest::ReloadSnapshot {
            path: custom_path.to_string_lossy().into_owned(),
        }),
        IpcResponse::Ok
    );

    // GetStats must reflect the reloaded custom snapshot.
    match client.send(&IpcRequest::GetStats) {
        IpcResponse::Stats(st) => {
            assert!(st.custom_snapshot_loaded);
            assert_eq!(st.dict_entries, 1);
        }
        other => panic!("expected Stats after reload, got {other:?}"),
    }

    // Immediately type initials/pinyin and commit the newly hot-loaded phrase.
    let last_resp = type_ascii(&client, "liangzixingtu").expect("typing custom phrase");
    match last_resp {
        IpcResponse::StateUpdate {
            consume,
            composition: Some(comp),
            ..
        } => {
            assert!(consume);
            assert_eq!(comp.candidates[0].text, "量子星图");
        }
        other => panic!("expected custom phrase candidate, got {other:?}"),
    }

    let commit = send_key(&client, 0x20, 0);
    assert_eq!(
        commit,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: Some("量子星图".to_owned()),
            composition: None,
            mode: InputMode::Chinese,
        }
    );
}

#[test]
fn startup_loads_active_ddict_and_falls_back_gracefully_when_corrupted() {
    // 1. Valid active.ddict auto-loaded on startup.
    let (pipe_ok, _guard_ok) = spawn_test_daemon_with_setup(true, |dir| {
        let bytes = CompiledDict::compile_rime_text("晨曦词库\tchen xi ci ku\t88888\n")
            .expect("compile active.ddict");
        CompiledDict::write_atomic(&dir.join("active.ddict"), &bytes).expect("write active.ddict");
    });
    let client_ok = PipeClient::connect_with_retry(&pipe_ok, Duration::from_secs(3));
    let _ = client_ok.send(&IpcRequest::Hello(ClientHello::new(
        std::process::id(),
        false,
        false,
    )));
    match client_ok.send(&IpcRequest::GetStats) {
        IpcResponse::Stats(st) => {
            assert!(st.custom_snapshot_loaded);
            assert_eq!(st.dict_entries, 1);
        }
        other => panic!("expected Stats with active.ddict, got {other:?}"),
    }
    let _ = type_ascii(&client_ok, "chenxiciku");
    let commit = send_key(&client_ok, 0x20, 0);
    assert_eq!(
        commit,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: Some("晨曦词库".to_owned()),
            composition: None,
            mode: InputMode::Chinese,
        }
    );

    // 2. Corrupted active.ddict must fall back cleanly to built-in starter dictionary.
    let (pipe_bad, _guard_bad) = spawn_test_daemon_with_setup(true, |dir| {
        fs::write(dir.join("active.ddict"), b"CORRUPTED_DDICT_BYTES")
            .expect("write corrupt active.ddict");
    });
    let client_bad = PipeClient::connect_with_retry(&pipe_bad, Duration::from_secs(3));
    let _ = client_bad.send(&IpcRequest::Hello(ClientHello::new(
        std::process::id(),
        false,
        false,
    )));
    match client_bad.send(&IpcRequest::GetStats) {
        IpcResponse::Stats(st) => {
            assert!(!st.custom_snapshot_loaded);
            assert!(st.dict_entries > 1);
        }
        other => panic!("expected fallback Stats, got {other:?}"),
    }
    let _ = type_ascii(&client_bad, "nihao");
    let fallback_commit = send_key(&client_bad, 0x20, 0);
    assert_eq!(
        fallback_commit,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: Some("你好".to_owned()),
            composition: None,
            mode: InputMode::Chinese,
        }
    );
}

#[test]
fn tab_in_offline_only_mode_preserves_top_candidates_and_never_commits_notice() {
    let (pipe_name, _guard) = spawn_test_daemon();
    let client = PipeClient::connect_with_retry(&pipe_name, Duration::from_secs(3));
    let _ = client.send(&IpcRequest::Hello(ClientHello::new(
        std::process::id(),
        false,
        false,
    )));

    let before_comp = match type_ascii(&client, "nihao").expect("typing nihao") {
        IpcResponse::StateUpdate {
            composition: Some(comp),
            ..
        } => comp,
        other => panic!("expected composition, got {other:?}"),
    };
    assert_eq!(before_comp.candidates[0].text, "你好");

    // First Tab in offline_only mode shows bottom notice without altering top 1..7 candidates.
    let tab1 = send_key(&client, 0x09, 0);
    assert_eq!(
        tab1,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: None,
            composition: Some(before_comp.clone()),
            mode: InputMode::Chinese,
        }
    );

    // Second Tab must NOT commit the "离线模式" notice string; candidates remain locked.
    let tab2 = send_key(&client, 0x09, 0);
    assert_eq!(
        tab2,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: None,
            composition: Some(before_comp),
            mode: InputMode::Chinese,
        }
    );

    // Pressing Space still commits the local candidate "你好".
    let space = send_key(&client, 0x20, 0);
    assert_eq!(
        space,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: Some("你好".to_owned()),
            composition: None,
            mode: InputMode::Chinese,
        }
    );
}

#[test]
fn tab_fetches_caches_and_commits_translation_on_second_tab() {
    // Start a minimal local loopback mock OpenAI server.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback mock server");
    let addr = listener.local_addr().expect("mock server local_addr");
    let hit_count = Arc::new(AtomicUsize::new(0));
    let auth_ok = Arc::new(AtomicUsize::new(0));
    let hit_clone = Arc::clone(&hit_count);
    let auth_clone = Arc::clone(&auth_ok);

    let _mock_thread = std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            if req
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-daimon-mock-token")
            {
                auth_clone.fetch_add(1, Ordering::SeqCst);
            }
            hit_clone.fetch_add(1, Ordering::SeqCst);

            let body = r#"{"choices":[{"message":{"role":"assistant","content":"Hello World"}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });

    let api_key_hex = dpapi_encrypt_hex_for_test(b"sk-daimon-mock-token");
    let endpoint = format!("http://{}/v1/chat/completions", addr);

    let (pipe_name, _guard) = spawn_test_daemon_with_setup(false, |dir| {
        let cfg = format!(
            "offline_only = false\n\
             translate_target_lang = \"en\"\n\
             ai_endpoint = \"{endpoint}\"\n\
             ai_model = \"mock-gpt\"\n\
             api_key_dpapi_hex = \"{api_key_hex}\"\n\
             aux_auto_debounce_ms = 0\n"
        );
        fs::write(dir.join("config.toml"), cfg).expect("write config.toml");
    });

    let client = PipeClient::connect_with_retry(&pipe_name, Duration::from_secs(3));
    let _ = client.send(&IpcRequest::Hello(ClientHello::new(
        std::process::id(),
        false,
        false,
    )));

    // 1. Type "nihao" and press Tab -> triggers async WinHTTP request (candidates unchanged).
    let comp_before = match type_ascii(&client, "nihao").expect("typing nihao") {
        IpcResponse::StateUpdate {
            composition: Some(comp),
            ..
        } => comp,
        other => panic!("expected composition, got {other:?}"),
    };
    let tab_loading = send_key(&client, 0x09, 0);
    assert_eq!(
        tab_loading,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: None,
            composition: Some(comp_before.clone()),
            mode: InputMode::Chinese,
        }
    );

    // Wait for the background worker to finish fetching and populating the LRU cache.
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut committed_first = None;
    while Instant::now() < deadline {
        if hit_count.load(Ordering::SeqCst) >= 1 {
            std::thread::sleep(Duration::from_millis(60));
            let resp = send_key(&client, 0x09, 0);
            if let IpcResponse::StateUpdate {
                consume: true,
                commit_text: Some(text),
                composition: None,
                mode: InputMode::Chinese,
            } = resp
            {
                committed_first = Some(text);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(committed_first.as_deref(), Some("Hello World"));
    assert_eq!(hit_count.load(Ordering::SeqCst), 1);
    assert_eq!(auth_ok.load(Ordering::SeqCst), 1);

    // 2. Type "nihao" again -> Tab hits 256-entry LRU cache immediately (0ms / 0 HTTP calls),
    //    and immediate second Tab commits "Hello World" directly!
    let _ = type_ascii(&client, "nihao");
    let tab_cached = send_key(&client, 0x09, 0);
    assert_eq!(
        tab_cached,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: None,
            composition: Some(comp_before),
            mode: InputMode::Chinese,
        }
    );
    let tab_commit_cached = send_key(&client, 0x09, 0);
    assert_eq!(
        tab_commit_cached,
        IpcResponse::StateUpdate {
            consume: true,
            commit_text: Some("Hello World".to_owned()),
            composition: None,
            mode: InputMode::Chinese,
        }
    );
    // Zero additional HTTP requests were made on cache hit.
    assert_eq!(hit_count.load(Ordering::SeqCst), 1);
}

#[test]
fn tsf_protocol_shift_toggle_works_idle_composing_and_with_shift_a() {
    use daimon_ipc::protocol::{modifiers, KeyAction};

    let tsf_send = |client: &PipeClient, ev: KeyEvent| -> (bool, Option<IpcResponse>) {
        match client.send(&IpcRequest::TestKey(ev)) {
            IpcResponse::Action(KeyAction::Consumed { .. }) => {
                (true, Some(client.send(&IpcRequest::Key(ev))))
            }
            IpcResponse::Action(KeyAction::PassThrough) => (false, None),
            other => panic!("unexpected TestKey response: {other:?}"),
        }
    };

    let (pipe_name, _guard) = spawn_test_daemon();
    let client = PipeClient::connect_with_retry(&pipe_name, Duration::from_secs(3));
    let _ = client.send(&IpcRequest::Hello(ClientHello::new(
        std::process::id(),
        false,
        false,
    )));

    // 1. Initial mode is Chinese (`TestKey('n')` -> Consumed).
    let ev_n = KeyEvent {
        virtual_key: b'N' as u16,
        scan_code: 0x31,
        modifiers: 0,
        is_key_up: false,
    };
    assert!(matches!(
        client.send(&IpcRequest::TestKey(ev_n)),
        IpcResponse::Action(KeyAction::Consumed { .. })
    ));

    // 2. Single Shift tap (strict TSF: PassThrough on down & up) toggles to English.
    let shift_down = KeyEvent {
        virtual_key: 0x10,
        scan_code: 0x2A,
        modifiers: modifiers::SHIFT,
        is_key_up: false,
    };
    let shift_up = KeyEvent {
        virtual_key: 0x10,
        scan_code: 0x2A,
        modifiers: 0,
        is_key_up: true,
    };
    let (c_down, _) = tsf_send(&client, shift_down);
    let (c_up, _) = tsf_send(&client, shift_up);
    assert!(!c_down);
    assert!(!c_up);

    let ev_a = KeyEvent {
        virtual_key: b'A' as u16,
        scan_code: 0x1E,
        modifiers: 0,
        is_key_up: false,
    };
    assert!(matches!(
        client.send(&IpcRequest::TestKey(ev_a)),
        IpcResponse::Action(KeyAction::PassThrough)
    ));

    // 3. Shift+A in English stays in English.
    let _ = tsf_send(&client, shift_down);
    let _ = tsf_send(
        &client,
        KeyEvent {
            virtual_key: b'A' as u16,
            scan_code: 0x1E,
            modifiers: modifiers::SHIFT,
            is_key_up: false,
        },
    );
    let _ = tsf_send(&client, shift_up);
    let ev_b = KeyEvent {
        virtual_key: b'B' as u16,
        scan_code: 0x30,
        modifiers: 0,
        is_key_up: false,
    };
    assert!(matches!(
        client.send(&IpcRequest::TestKey(ev_b)),
        IpcResponse::Action(KeyAction::PassThrough)
    ));

    // 4. Second clean Shift tap switches back to Chinese.
    let _ = tsf_send(&client, shift_down);
    let _ = tsf_send(&client, shift_up);
    assert!(matches!(
        client.send(&IpcRequest::TestKey(ev_n)),
        IpcResponse::Action(KeyAction::Consumed { .. })
    ));

    // 5. Typing "nihao" via strict TSF semantics then Shift tap commits "nihao" and enters English.
    for (vk, sc) in [
        (b'N' as u16, 0x31),
        (b'I' as u16, 0x17),
        (b'H' as u16, 0x23),
        (b'A' as u16, 0x1E),
        (b'O' as u16, 0x18),
    ] {
        let (consumed, _) = tsf_send(
            &client,
            KeyEvent {
                virtual_key: vk,
                scan_code: sc,
                modifiers: 0,
                is_key_up: false,
            },
        );
        assert!(consumed);
    }
    let (cd, _) = tsf_send(&client, shift_down);
    assert!(!cd);
    let (cu, resp) = tsf_send(&client, shift_up);
    assert!(cu);
    assert_eq!(
        resp,
        Some(IpcResponse::StateUpdate {
            consume: true,
            commit_text: Some("nihao".to_owned()),
            composition: None,
            mode: InputMode::English,
        })
    );
}
