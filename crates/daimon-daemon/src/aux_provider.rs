// SPDX-License-Identifier: Apache-2.0
//! BYOK auxiliary row provider (Translation / AI Continuation) for `daimon-daemon`.
//!
//! Design invariants:
//! - Zero `winhttp.dll` and zero `crypt32.dll` imports inside `daimon-daemon.exe`.
//!   When `offline_only == false`, outbound HTTPS requests and DPAPI key decryption
//!   are delegated to the one-shot sibling worker `daimon-sync.exe --aux-stdin`
//!   over an anonymous stdin/stdout pipe (never command-line arguments).
//! - Hard `offline_only` gate enforced both before queuing and inside the worker thread.
//! - Dedicated background worker thread (`mpsc::Receiver::recv`) consumes 0% idle CPU
//!   and discards stale responses via a monotonic `generation: u64` counter.
//! - Reserves `OfflineNmtSlot` / `DisabledOfflineNmtSlot` for future local NMT subprocesses.

use crate::candidate_ui::CandidateUiHandle;
use crate::config::{log_diag, DaemonConfig};
use crate::security::zeroize_u8_slice;
use std::collections::HashMap;
use std::hash::Hash;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Default capacity of the in-memory auxiliary result LRU cache.
pub const DEFAULT_LRU_CAPACITY: usize = 256;
/// Strict HTTP resolve/connect/send/receive timeout in milliseconds.
pub const DEFAULT_HTTP_TIMEOUT_MS: i32 = 4_000;
/// Maximum response line length accepted from `daimon-sync.exe --aux-stdin`.
const MAX_BRIDGE_STDOUT_BYTES: usize = 32 * 1024;

/// Auxiliary bottom-row operation kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuxKind {
    Translation,
    Continuation,
}

impl AuxKind {
    pub fn ready_label(self) -> &'static str {
        match self {
            Self::Translation => "Tab ↵ 译",
            Self::Continuation => "Tab ↵ 续",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Translation => "译",
            Self::Continuation => "续",
        }
    }

    fn wire_mode(self) -> &'static str {
        match self {
            Self::Translation => "translation",
            Self::Continuation => "continuation",
        }
    }
}

/// Renderable state for the dedicated auxiliary bottom row below local candidates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuxSlot {
    pub kind: AuxKind,
    pub label: String,
    pub text: String,
    pub loading: bool,
    pub target_lang: String,
}

impl AuxSlot {
    pub fn ready(kind: AuxKind, text: impl Into<String>, target_lang: impl Into<String>) -> Self {
        Self {
            kind,
            label: kind.ready_label().to_owned(),
            text: text.into(),
            loading: false,
            target_lang: target_lang.into(),
        }
    }

    pub fn loading(kind: AuxKind, target_lang: impl Into<String>) -> Self {
        Self {
            kind,
            label: kind.short_label().to_owned(),
            text: "请求中...".to_owned(),
            loading: true,
            target_lang: target_lang.into(),
        }
    }

    pub fn notice(kind: AuxKind, message: impl Into<String>, target_lang: impl Into<String>) -> Self {
        Self {
            kind,
            label: kind.short_label().to_owned(),
            text: message.into(),
            loading: false,
            target_lang: target_lang.into(),
        }
    }
}

/// Reserved extension trait for a lazy-loaded local offline NMT subprocess.
pub trait OfflineNmtSlot: Send + Sync {
    fn is_available(&self) -> bool;
    fn translate(&self, source_text: &str, target_lang: &str) -> Result<String, String>;
}

/// Zero-overhead placeholder shipped when offline NMT is disabled.
#[derive(Debug, Default, Clone, Copy)]
pub struct DisabledOfflineNmtSlot;

impl OfflineNmtSlot for DisabledOfflineNmtSlot {
    fn is_available(&self) -> bool {
        false
    }

    fn translate(&self, _source_text: &str, _target_lang: &str) -> Result<String, String> {
        Err("offline NMT slot is disabled".to_owned())
    }
}

/// Pure-Rust bounded LRU cache (capacity defaults to 256).
#[derive(Debug, Clone)]
pub struct LruCache<K, V> {
    capacity: usize,
    tick: u64,
    entries: HashMap<K, (V, u64)>,
}

impl<K: Eq + Hash + Clone, V: Clone> LruCache<K, V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            tick: 0,
            entries: HashMap::with_capacity(capacity.min(DEFAULT_LRU_CAPACITY)),
        }
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&mut self, key: &K) -> Option<V> {
        if self.capacity == 0 {
            return None;
        }
        let next_tick = self.bump_tick();
        if let Some((val, last_used)) = self.entries.get_mut(key) {
            *last_used = next_tick;
            Some(val.clone())
        } else {
            None
        }
    }

    pub fn put(&mut self, key: K, value: V) {
        if self.capacity == 0 {
            return;
        }
        let next_tick = self.bump_tick();
        if let Some((existing_val, last_used)) = self.entries.get_mut(&key) {
            *existing_val = value;
            *last_used = next_tick;
            return;
        }
        if self.entries.len() >= self.capacity {
            if let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, ts))| *ts)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&evict_key);
            }
        }
        self.entries.insert(key, (value, next_tick));
    }

    fn bump_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AuxCacheKey {
    pub kind: AuxKind,
    pub target_lang: String,
    pub source_text: String,
}

/// Runtime subset of `DaemonConfig` needed by `AuxProvider`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuxConfig {
    pub offline_only: bool,
    pub translate_target_lang: String,
    pub ai_endpoint: String,
    pub ai_model: String,
    pub api_key_dpapi_hex: String,
    pub aux_auto_debounce_ms: u32,
    pub timeout_ms: i32,
    pub continuation_enabled: bool,
    pub cache_enabled: bool,
}

impl AuxConfig {
    pub fn from_daemon_config(cfg: &DaemonConfig) -> Self {
        Self {
            offline_only: cfg.offline_only,
            translate_target_lang: if cfg.translate_target_lang.trim().is_empty() {
                "en".to_owned()
            } else {
                cfg.translate_target_lang.trim().to_owned()
            },
            ai_endpoint: cfg.ai_endpoint.trim().to_owned(),
            ai_model: cfg.ai_model.trim().to_owned(),
            api_key_dpapi_hex: cfg.api_key_dpapi_hex.trim().to_owned(),
            aux_auto_debounce_ms: cfg.aux_auto_debounce_ms,
            timeout_ms: cfg.ai_timeout_ms.clamp(2000, 15000) as i32,
            continuation_enabled: cfg.ai_continuation_enabled,
            cache_enabled: cfg.ai_cache_enabled,
        }
    }

    pub fn is_api_configured(&self) -> bool {
        if self.ai_endpoint.is_empty() {
            return false;
        }
        if !self.api_key_dpapi_hex.is_empty() {
            return true;
        }
        parse_endpoint_url(&self.ai_endpoint)
            .map(|u| is_loopback_host(&u.host))
            .unwrap_or(false)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AuxActiveState {
    client_id: u64,
    generation: u64,
    source_text: String,
    slot: AuxSlot,
    committable: bool,
}

struct AuxJob {
    client_id: u64,
    generation: u64,
    kind: AuxKind,
    source_text: String,
    target_lang: String,
    ui: Option<CandidateUiHandle>,
}

/// Asynchronous BYOK translation & continuation provider with 256-entry LRU cache
/// and generation-based stale-response discarding.
pub struct AuxProvider {
    config: Arc<RwLock<AuxConfig>>,
    cache: Arc<Mutex<LruCache<AuxCacheKey, String>>>,
    offline_nmt: Arc<dyn OfflineNmtSlot>,
    generation: Arc<AtomicU64>,
    active_state: Arc<Mutex<Option<AuxActiveState>>>,
    tx: Mutex<Option<mpsc::Sender<AuxJob>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl AuxProvider {
    pub fn new(config: AuxConfig) -> Self {
        Self::with_offline_nmt(config, Arc::new(DisabledOfflineNmtSlot))
    }

    pub fn with_offline_nmt(config: AuxConfig, offline_nmt: Arc<dyn OfflineNmtSlot>) -> Self {
        let shared_cfg = Arc::new(RwLock::new(config));
        let cache = Arc::new(Mutex::new(LruCache::new(DEFAULT_LRU_CAPACITY)));
        let generation = Arc::new(AtomicU64::new(1));
        let active_state = Arc::new(Mutex::new(None));
        let (tx, rx) = mpsc::channel::<AuxJob>();

        let worker_cfg = Arc::clone(&shared_cfg);
        let worker_cache = Arc::clone(&cache);
        let worker_gen = Arc::clone(&generation);
        let worker_state = Arc::clone(&active_state);

        let worker = thread::Builder::new()
            .name("daimon-aux-worker".to_owned())
            .spawn(move || {
                run_aux_worker(rx, worker_cfg, worker_cache, worker_gen, worker_state);
            })
            .ok();

        Self {
            config: shared_cfg,
            cache,
            offline_nmt,
            generation,
            active_state,
            tx: Mutex::new(Some(tx)),
            worker: Mutex::new(worker),
        }
    }

    pub fn update_config(&self, config: AuxConfig) {
        let should_clear_cache = self.config.read().ok().is_some_and(|old| {
            !config.cache_enabled
                || old.ai_endpoint != config.ai_endpoint
                || old.ai_model != config.ai_model
                || old.translate_target_lang != config.translate_target_lang
        });
        if let Ok(mut g) = self.config.write() {
            *g = config;
        }
        if should_clear_cache {
            if let Ok(mut c) = self.cache.lock() {
                c.entries.clear();
            }
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut st) = self.active_state.lock() {
            *st = None;
        }
    }

    fn snapshot_config(&self) -> AuxConfig {
        self.config
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| AuxConfig {
                offline_only: true,
                translate_target_lang: "en".to_owned(),
                ai_endpoint: String::new(),
                ai_model: String::new(),
                api_key_dpapi_hex: String::new(),
                aux_auto_debounce_ms: 0,
                timeout_ms: DEFAULT_HTTP_TIMEOUT_MS,
                continuation_enabled: true,
                cache_enabled: true,
            })
    }

    /// Performs an explicit user-initiated connectivity check via `daimon-sync.exe --aux-stdin`.
    pub fn test_connection(
        &self,
        endpoint: &str,
        model: &str,
        api_key_dpapi_hex: &str,
    ) -> (bool, u32, String) {
        let ep = endpoint.trim();
        if ep.is_empty() {
            return (false, 0, "请先选择预设或填写 API Endpoint".to_owned());
        }
        if parse_endpoint_url(ep).is_err() {
            return (
                false,
                0,
                "Endpoint 地址无效（须为 https:// 或本机 http://127.0.0.1）".to_owned(),
            );
        }
        let payload = format!(
            "test\t{}\t{}\t{}\t6000\n",
            tsv_escape(ep),
            tsv_escape(model.trim()),
            tsv_escape(api_key_dpapi_hex.trim()),
        );
        let started = Instant::now();
        match run_sync_aux_bridge(payload, Duration::from_millis(8_500)) {
            Ok(line) => parse_test_bridge_response(&line, started.elapsed().as_millis() as u32),
            Err(msg) => (
                false,
                started.elapsed().as_millis().min(u32::MAX as u128) as u32,
                msg,
            ),
        }
    }

    #[allow(dead_code)]
    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    #[allow(dead_code)]
    pub fn insert_cache(&self, kind: AuxKind, target_lang: &str, source_text: &str, result: &str) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.put(
                AuxCacheKey {
                    kind,
                    target_lang: target_lang.to_owned(),
                    source_text: source_text.to_owned(),
                },
                result.to_owned(),
            );
        }
    }

    pub fn current_slot_for(&self, client_id: u64) -> Option<AuxSlot> {
        let cur_gen = self.generation.load(Ordering::Acquire);
        let guard = self.active_state.lock().ok()?;
        let state = guard.as_ref()?;
        if state.client_id == client_id && state.generation == cur_gen {
            Some(state.slot.clone())
        } else {
            None
        }
    }

    pub fn take_ready_commit(&self, client_id: u64, source_text: &str) -> Option<String> {
        let cur_gen = self.generation.load(Ordering::Acquire);
        let mut guard = self.active_state.lock().ok()?;
        let is_ready = guard.as_ref().is_some_and(|st| {
            st.client_id == client_id
                && st.generation == cur_gen
                && st.source_text == source_text
                && st.committable
                && !st.slot.loading
                && !st.slot.text.is_empty()
        });
        if !is_ready {
            return None;
        }
        let taken = guard.take()?;
        self.generation.fetch_add(1, Ordering::AcqRel);
        Some(taken.slot.text)
    }

    pub fn invalidate_client(&self, client_id: u64) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.active_state.lock() {
            if guard.as_ref().is_some_and(|st| st.client_id == client_id) {
                *guard = None;
            }
        }
    }

    pub fn trigger(
        &self,
        client_id: u64,
        kind: AuxKind,
        source_text: &str,
        ui: Option<CandidateUiHandle>,
    ) -> AuxSlot {
        let cfg = self.snapshot_config();
        let gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let target_lang = cfg.translate_target_lang.clone();
        let cache_key = AuxCacheKey {
            kind,
            target_lang: target_lang.clone(),
            source_text: source_text.to_owned(),
        };

        if kind == AuxKind::Continuation && !cfg.continuation_enabled {
            let slot = AuxSlot::notice(kind, "续写已关", target_lang);
            self.set_active_state(AuxActiveState {
                client_id,
                generation: gen,
                source_text: source_text.to_owned(),
                slot: slot.clone(),
                committable: false,
            });
            return slot;
        }

        if cfg.cache_enabled {
            if let Ok(mut guard) = self.cache.lock() {
                if let Some(cached) = guard.get(&cache_key) {
                    let slot = AuxSlot::ready(kind, cached, target_lang);
                    self.set_active_state(AuxActiveState {
                        client_id,
                        generation: gen,
                        source_text: source_text.to_owned(),
                        slot: slot.clone(),
                        committable: true,
                    });
                    log_diag("aux.cache_hit", Some(0), Some(0));
                    return slot;
                }
            }
        }

        if kind == AuxKind::Translation && self.offline_nmt.is_available() {
            if let Ok(translated) = self.offline_nmt.translate(source_text, &target_lang) {
                let trimmed = translated.trim().to_owned();
                if !trimmed.is_empty() {
                    if let Ok(mut guard) = self.cache.lock() {
                        guard.put(cache_key, trimmed.clone());
                    }
                    let slot = AuxSlot::ready(kind, trimmed, target_lang);
                    self.set_active_state(AuxActiveState {
                        client_id,
                        generation: gen,
                        source_text: source_text.to_owned(),
                        slot: slot.clone(),
                        committable: true,
                    });
                    return slot;
                }
            }
        }

        if cfg.offline_only {
            let slot = AuxSlot::notice(kind, "离线模式", target_lang);
            self.set_active_state(AuxActiveState {
                client_id,
                generation: gen,
                source_text: source_text.to_owned(),
                slot: slot.clone(),
                committable: false,
            });
            log_diag("aux.blocked_offline", None, Some(0));
            return slot;
        }

        if !cfg.is_api_configured() {
            let slot = AuxSlot::notice(kind, "未配置API", target_lang);
            self.set_active_state(AuxActiveState {
                client_id,
                generation: gen,
                source_text: source_text.to_owned(),
                slot: slot.clone(),
                committable: false,
            });
            log_diag("aux.unconfigured", None, Some(0));
            return slot;
        }

        let slot = AuxSlot::loading(kind, target_lang.clone());
        self.set_active_state(AuxActiveState {
            client_id,
            generation: gen,
            source_text: source_text.to_owned(),
            slot: slot.clone(),
            committable: false,
        });

        let job = AuxJob {
            client_id,
            generation: gen,
            kind,
            source_text: source_text.to_owned(),
            target_lang,
            ui,
        };
        if let Ok(tx_guard) = self.tx.lock() {
            if let Some(ref sender) = *tx_guard {
                let _ = sender.send(job);
            }
        }

        slot
    }

    pub fn shutdown(&self) {
        if let Ok(mut tx_guard) = self.tx.lock() {
            *tx_guard = None;
        }
        if let Ok(mut w_guard) = self.worker.lock() {
            if let Some(handle) = w_guard.take() {
                let _ = handle.join();
            }
        }
    }

    fn set_active_state(&self, state: AuxActiveState) {
        if let Ok(mut guard) = self.active_state.lock() {
            *guard = Some(state);
        }
    }
}

impl Drop for AuxProvider {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_aux_worker(
    rx: mpsc::Receiver<AuxJob>,
    shared_config: Arc<RwLock<AuxConfig>>,
    cache: Arc<Mutex<LruCache<AuxCacheKey, String>>>,
    generation: Arc<AtomicU64>,
    active_state: Arc<Mutex<Option<AuxActiveState>>>,
) {
    while let Ok(job) = rx.recv() {
        if generation.load(Ordering::Acquire) != job.generation {
            continue;
        }
        let config = match shared_config.read() {
            Ok(g) => g.clone(),
            Err(_) => continue,
        };
        if config.offline_only {
            continue;
        }

        let started = Instant::now();
        let result = execute_aux_via_bridge(&config, job.kind, &job.target_lang, &job.source_text);
        let elapsed_us = started.elapsed().as_micros();

        if generation.load(Ordering::Acquire) != job.generation {
            log_diag("aux.stale_discarded", Some(elapsed_us), Some(0));
            continue;
        }

        match result {
            Ok(text) => {
                if config.cache_enabled {
                    if let Ok(mut c) = cache.lock() {
                        c.put(
                            AuxCacheKey {
                                kind: job.kind,
                                target_lang: job.target_lang.clone(),
                                source_text: job.source_text.clone(),
                            },
                            text.clone(),
                        );
                    }
                }
                let slot = AuxSlot::ready(job.kind, text, job.target_lang);
                let mut should_update_ui = false;
                if let Ok(mut st) = active_state.lock() {
                    if generation.load(Ordering::Acquire) == job.generation {
                        *st = Some(AuxActiveState {
                            client_id: job.client_id,
                            generation: job.generation,
                            source_text: job.source_text,
                            slot: slot.clone(),
                            committable: true,
                        });
                        should_update_ui = true;
                    }
                }
                if should_update_ui {
                    if let Some(ref ui) = job.ui {
                        ui.set_aux_slot(Some(slot));
                    }
                }
                log_diag("aux.request_ok", Some(elapsed_us), Some(200));
            }
            Err(status_code) => {
                let notice = if status_code == 401 || status_code == 403 {
                    "鉴权失败"
                } else if status_code == 408 {
                    "请求超时"
                } else {
                    "请求失败"
                };
                let slot = AuxSlot::notice(job.kind, notice, job.target_lang);
                let mut should_update_ui = false;
                if let Ok(mut st) = active_state.lock() {
                    if generation.load(Ordering::Acquire) == job.generation {
                        *st = Some(AuxActiveState {
                            client_id: job.client_id,
                            generation: job.generation,
                            source_text: job.source_text,
                            slot: slot.clone(),
                            committable: false,
                        });
                        should_update_ui = true;
                    }
                }
                if should_update_ui {
                    if let Some(ref ui) = job.ui {
                        ui.set_aux_slot(Some(slot));
                    }
                }
                log_diag("aux.request_failed", Some(elapsed_us), Some(status_code));
            }
        }
    }
}

fn sibling_sync_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let cand = dir.join("daimon-sync.exe");
    cand.is_file().then_some(cand)
}

fn run_sync_aux_bridge(mut payload: String, timeout: Duration) -> Result<String, String> {
    let Some(sync_exe) = sibling_sync_exe() else {
        unsafe {
            zeroize_u8_slice(payload.as_bytes_mut());
        }
        return Err("未找到 daimon-sync.exe 辅助组件".to_owned());
    };

    let mut child = Command::new(&sync_exe)
        .arg("--aux-stdin")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动 daimon-sync.exe".to_owned())?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.as_bytes());
        let _ = stdin.flush();
    }
    unsafe {
        zeroize_u8_slice(payload.as_bytes_mut());
    }

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("请求超时".to_owned());
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("辅助请求执行失败".to_owned());
            }
        }
    }

    let mut out = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = stdout
            .take(MAX_BRIDGE_STDOUT_BYTES as u64)
            .read_to_end(&mut out);
    }
    let text = String::from_utf8(out).map_err(|_| "辅助响应编码异常".to_owned())?;
    let first_line = text.lines().next().unwrap_or("").trim_end_matches('\r');
    if first_line.is_empty() {
        Err("辅助组件无响应".to_owned())
    } else {
        Ok(first_line.to_owned())
    }
}

fn execute_aux_via_bridge(
    config: &AuxConfig,
    kind: AuxKind,
    target_lang: &str,
    source_text: &str,
) -> Result<String, i32> {
    if config.offline_only {
        return Err(-1);
    }
    let timeout_ms = config.timeout_ms.clamp(500, 15_000);
    let payload = format!(
        "aux\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        kind.wire_mode(),
        tsv_escape(&config.ai_endpoint),
        tsv_escape(&config.ai_model),
        tsv_escape(&config.api_key_dpapi_hex),
        tsv_escape(target_lang),
        tsv_escape(source_text),
        timeout_ms,
    );
    let wait = Duration::from_millis(timeout_ms as u64 + 2_500);
    let line = run_sync_aux_bridge(payload, wait).map_err(|_| 408)?;
    let parts: Vec<&str> = line.splitn(4, '\t').collect();
    match parts.first().copied() {
        Some("OK") if parts.len() >= 3 => {
            let text = tsv_unescape(line.splitn(3, '\t').nth(2).unwrap_or(""));
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Err(-5)
            } else {
                Ok(trimmed.to_owned())
            }
        }
        Some("ERR") if parts.len() >= 2 => Err(parts[1].parse::<i32>().unwrap_or(-1)),
        _ => Err(-1),
    }
}

fn parse_test_bridge_response(line: &str, fallback_ms: u32) -> (bool, u32, String) {
    let mut parts = line.splitn(4, '\t');
    match parts.next() {
        Some("OK") => {
            let ms = parts
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(fallback_ms);
            let msg = parts
                .next()
                .map(|s| {
                    let rest = line.splitn(3, '\t').nth(2).unwrap_or(s);
                    tsv_unescape(rest)
                })
                .unwrap_or_else(|| format!("连接成功 ({ms} ms)"));
            (true, ms, msg)
        }
        Some("ERR") => {
            let _code = parts.next();
            let ms = parts
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(fallback_ms);
            let msg = parts
                .next()
                .map(tsv_unescape)
                .unwrap_or_else(|| "无法连接服务器或请求超时".to_owned());
            (false, ms, msg)
        }
        _ => (false, fallback_ms, "辅助组件返回格式异常".to_owned()),
    }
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

/// Parsed endpoint URL components used for offline validation in the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub is_https: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub fn parse_endpoint_url(raw: &str) -> Result<ParsedUrl, String> {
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

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_cache_hits_promotes_and_evicts_least_recently_used() {
        let mut cache = LruCache::new(3);
        cache.put("a", 1);
        cache.put("b", 2);
        cache.put("c", 3);
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&"a"), Some(1));
        cache.put("d", 4);
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&"b"), None);
        assert_eq!(cache.get(&"a"), Some(1));
        assert_eq!(cache.get(&"c"), Some(3));
        assert_eq!(cache.get(&"d"), Some(4));
    }

    #[test]
    fn lru_cache_enforces_256_entry_capacity() {
        let mut cache = LruCache::new(DEFAULT_LRU_CAPACITY);
        for i in 0..300usize {
            cache.put(i, format!("val_{i}"));
        }
        assert_eq!(cache.len(), 256);
        assert_eq!(cache.get(&0), None);
        assert_eq!(cache.get(&43), None);
        assert_eq!(cache.get(&44), Some("val_44".to_owned()));
        assert_eq!(cache.get(&299), Some("val_299".to_owned()));
    }

    #[test]
    fn url_parser_accepts_https_and_loopback_http_and_rejects_at() {
        let u1 = parse_endpoint_url("https://api.openai.com/v1/chat/completions").unwrap();
        assert_eq!(
            u1,
            ParsedUrl {
                is_https: true,
                host: "api.openai.com".to_owned(),
                port: 443,
                path: "/v1/chat/completions".to_owned(),
            }
        );
        let u3 = parse_endpoint_url("http://127.0.0.1:11434/v1/chat/completions").unwrap();
        assert!(!u3.is_https);
        assert_eq!(u3.port, 11434);
        assert!(parse_endpoint_url("http://api.openai.com/v1/chat/completions").is_err());
        assert!(parse_endpoint_url("https://user@api.openai.com/v1").is_err());
        assert!(parse_endpoint_url("ftp://example.com/v1").is_err());
    }

    #[test]
    fn offline_only_strictly_blocks_network_and_preserves_cache_hits() {
        let cfg = AuxConfig {
            offline_only: true,
            translate_target_lang: "en".to_owned(),
            ai_endpoint: "http://127.0.0.1:9/v1/chat/completions".to_owned(),
            ai_model: "test".to_owned(),
            api_key_dpapi_hex: "deadbeef".to_owned(),
            aux_auto_debounce_ms: 0,
            timeout_ms: 500,
            continuation_enabled: true,
            cache_enabled: true,
        };
        let provider = AuxProvider::new(cfg);
        let slot = provider.trigger(1, AuxKind::Translation, "世界", None);
        assert_eq!(slot.text, "离线模式");
        assert!(!slot.loading);
        assert_eq!(provider.take_ready_commit(1, "世界"), None);

        provider.insert_cache(AuxKind::Translation, "en", "你好", "Hello");
        let cached_slot = provider.trigger(1, AuxKind::Translation, "你好", None);
        assert_eq!(cached_slot.text, "Hello");
        assert_eq!(cached_slot.label, "Tab ↵ 译");
        assert!(!cached_slot.loading);
        assert_eq!(provider.take_ready_commit(1, "你好"), Some("Hello".to_owned()));
        assert_eq!(provider.take_ready_commit(1, "你好"), None);
    }

    #[test]
    fn disabled_offline_nmt_slot_is_zero_overhead_and_unavailable() {
        let nmt = DisabledOfflineNmtSlot;
        assert!(!nmt.is_available());
        assert!(nmt.translate("你好", "en").is_err());
        assert_eq!(std::mem::size_of::<DisabledOfflineNmtSlot>(), 0);
    }

    #[test]
    fn invalidation_bumps_generation_and_clears_slot() {
        let cfg = AuxConfig {
            offline_only: true,
            translate_target_lang: "en".to_owned(),
            ai_endpoint: String::new(),
            ai_model: String::new(),
            api_key_dpapi_hex: String::new(),
            aux_auto_debounce_ms: 0,
            timeout_ms: 500,
            continuation_enabled: true,
            cache_enabled: true,
        };
        let provider = AuxProvider::new(cfg);
        provider.insert_cache(AuxKind::Translation, "en", "你好", "Hello");
        let slot = provider.trigger(42, AuxKind::Translation, "你好", None);
        assert_eq!(slot.text, "Hello");
        assert!(provider.current_slot_for(42).is_some());
        let g1 = provider.current_generation();
        provider.invalidate_client(42);
        let g2 = provider.current_generation();
        assert!(g2 > g1);
        assert!(provider.current_slot_for(42).is_none());
        assert_eq!(provider.take_ready_commit(42, "你好"), None);
    }
}
