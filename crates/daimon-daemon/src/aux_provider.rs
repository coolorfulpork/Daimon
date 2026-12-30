// SPDX-License-Identifier: Apache-2.0
//! BYOK auxiliary row provider (Translation / AI Continuation) for `daimon-daemon`.
//!
//! Design invariants:
//! - Strictly zero third-party crates: pure-Rust 256-entry LRU cache, recursive-descent
//!   JSON parser, and native WinHTTP POST client with bounded timeout and response cap.
//! - Hard `offline_only` gate enforced both before queuing and inside the worker thread
//!   so zero network requests are ever initiated when `offline_only == true`.
//! - API keys are stored exclusively as DPAPI hex ciphertext (`api_key_dpapi_hex`),
//!   decrypted transiently only for the active request, and volatile-zeroed immediately.
//! - Dedicated background worker thread (`mpsc::Receiver::recv`) consumes 0% idle CPU
//!   and discards stale responses via a monotonic `generation: u64` counter.
//! - Reserves `OfflineNmtSlot` / `DisabledOfflineNmtSlot` for v1.1 offline NMT subprocess
//!   with zero v1.0 memory footprint.

use crate::candidate_ui::CandidateUiHandle;
use crate::config::{log_diag, DaemonConfig};
use crate::security::{dpapi_unprotect_hex, zeroize_u16_slice};
use std::collections::HashMap;
use std::ffi::c_void;
use std::hash::Hash;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

/// Default capacity of the in-memory auxiliary result LRU cache.
pub const DEFAULT_LRU_CAPACITY: usize = 256;
/// Strict WinHTTP resolve/connect/send/receive timeout in milliseconds.
pub const DEFAULT_HTTP_TIMEOUT_MS: i32 = 4_000;
/// Maximum HTTP response payload accepted from an OpenAI-compatible endpoint.
const MAX_HTTP_RESPONSE_BYTES: usize = 64 * 1024;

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
}

/// Renderable state for the dedicated auxiliary bottom row below local candidates `1..7`.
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

/// Reserved v1.1 extension trait for a lazy-loaded local offline NMT subprocess.
pub trait OfflineNmtSlot: Send + Sync {
    fn is_available(&self) -> bool;
    fn translate(&self, source_text: &str, target_lang: &str) -> Result<String, String>;
}

/// Zero-overhead placeholder shipped in v1.0 (allocates no memory and spawns no subprocess).
#[derive(Debug, Default, Clone, Copy)]
pub struct DisabledOfflineNmtSlot;

impl OfflineNmtSlot for DisabledOfflineNmtSlot {
    fn is_available(&self) -> bool {
        false
    }

    fn translate(&self, _source_text: &str, _target_lang: &str) -> Result<String, String> {
        Err("offline NMT slot is disabled in v1.0".to_owned())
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
        // Allow keyless requests strictly to loopback hosts (e.g. local Ollama).
        parse_endpoint_url(&self.ai_endpoint)
            .map(|u| is_loopback_host(&u.host))
            .unwrap_or(false)
    }
}

/// Tracked auxiliary slot state associated with the active composition.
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

    /// Hot-updates runtime AI configuration (offline flag, endpoint, model, DPAPI key, target lang).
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

    /// Performs an explicit user-initiated OpenAI-compatible connectivity check.
    /// Sends a tiny `"ping"` completion (`max_tokens: 4`, 6s timeout) and returns
    /// `(ok, latency_ms, human_readable_zh_message)`.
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
        let parsed_url = match parse_endpoint_url(ep) {
            Ok(u) => u,
            Err(_) => {
                return (
                    false,
                    0,
                    "Endpoint 地址无效（须为 https:// 或本机 http://127.0.0.1）".to_owned(),
                );
            }
        };

        let is_local = is_loopback_host(&parsed_url.host);
        let key_hex = api_key_dpapi_hex.trim();
        let decrypted_guard = if !key_hex.is_empty() {
            match dpapi_unprotect_hex(key_hex) {
                Ok(b) => Some(b),
                Err(_) => {
                    return (false, 0, "API Key 解密失败，请重新粘贴并保存".to_owned());
                }
            }
        } else {
            None
        };

        let key_str = match decrypted_guard.as_ref() {
            Some(b) => match b.as_str() {
                Ok(s) => s.trim(),
                Err(_) => return (false, 0, "API Key 编码异常，请重新粘贴".to_owned()),
            },
            None => "",
        };

        if key_str.is_empty() && !is_local {
            return (false, 0, "请先粘贴对应的 API Key".to_owned());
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
        let res = winhttp_post_json(&parsed_url, key_str, body.as_bytes(), 6_000);
        let latency_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
        drop(decrypted_guard);

        match res {
            Ok((status, resp_body)) if (200..300).contains(&status) => {
                let detail = std::str::from_utf8(&resp_body)
                    .ok()
                    .and_then(|s| parse_openai_response(s).ok())
                    .map(|_| format!("连接成功 ({latency_ms} ms)"))
                    .unwrap_or_else(|| format!("连接成功 HTTP {status} ({latency_ms} ms)"));
                (true, latency_ms, detail)
            }
            Ok((401, _)) | Ok((403, _)) => (
                false,
                latency_ms,
                "鉴权失败 (401/403)：API Key 无效或无权限".to_owned(),
            ),
            Ok((404, _)) => (
                false,
                latency_ms,
                "地址或模型不存在 (404)：请检查 Endpoint / Model".to_owned(),
            ),
            Ok((429, _)) => (
                false,
                latency_ms,
                "请求被限流或余额不足 (429)".to_owned(),
            ),
            Ok((status, _)) => (
                false,
                latency_ms,
                format!("服务端返回异常状态 (HTTP {status})"),
            ),
            Err(_) => (
                false,
                latency_ms,
                "无法连接服务器或请求超时（请检查网络/代理）".to_owned(),
            ),
        }
    }

    #[allow(dead_code)]
    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Inserts an entry directly into the 256-entry LRU cache (useful for prewarming/tests).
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

    /// Returns the currently displayed `AuxSlot` for `client_id`, if still fresh.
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

    /// Consumes and returns a ready committable auxiliary result for `(client_id, source_text)`.
    /// Returns `None` if no result is ready yet or the active slot is only a notice/loading row.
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

    /// Invalidates any in-flight or displayed auxiliary slot for `client_id`
    /// by advancing `generation` and clearing active state.
    pub fn invalidate_client(&self, client_id: u64) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.active_state.lock() {
            if guard.as_ref().is_some_and(|st| st.client_id == client_id) {
                *guard = None;
            }
        }
    }

    /// Triggers an auxiliary translation/continuation request for `source_text`.
    /// Returns the immediate `AuxSlot` to render in the dedicated bottom row
    /// (cache hit -> ready, offline -> `"离线模式"`, unconfigured -> `"未配置API"`,
    /// online configured -> loading while worker executes asynchronously).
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

        // 0. Block continuation if explicitly disabled by user.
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

        // 1. Check 256-entry LRU cache first (0ms / 0 token) when caching is enabled.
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

        // 2. Try optional offline NMT slot (v1.1 hook; disabled in v1.0).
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

        // 3. Hard offline_only gate: never touch WinHTTP.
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

        // 4. Require endpoint + DPAPI-encrypted API key.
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

        // 5. Enqueue non-blocking async request and immediately show loading state.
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

    /// Gracefully stops the background worker thread.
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
        // Drop immediately if superseded while queued.
        if generation.load(Ordering::Acquire) != job.generation {
            continue;
        }

        let config = match shared_config.read() {
            Ok(g) => g.clone(),
            Err(_) => continue,
        };

        // Secondary defense-in-depth offline_only check before any DPAPI/WinHTTP call.
        if config.offline_only {
            continue;
        }

        let started = Instant::now();
        let result = execute_openai_request(&config, job.kind, &job.target_lang, &job.source_text);
        let elapsed_us = started.elapsed().as_micros();

        // Discard stale responses so old requests never flash or overwrite newer candidates.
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

fn execute_openai_request(
    config: &AuxConfig,
    kind: AuxKind,
    target_lang: &str,
    source_text: &str,
) -> Result<String, i32> {
    if config.offline_only {
        return Err(-1);
    }
    let parsed_url = parse_endpoint_url(&config.ai_endpoint).map_err(|_| -2)?;

    // Decrypt API key transiently from DPAPI hex; ZeroizingBytes wipes plaintext on drop.
    let is_local = is_loopback_host(&parsed_url.host);
    let api_key_guard = if config.api_key_dpapi_hex.trim().is_empty() && is_local {
        None
    } else {
        Some(dpapi_unprotect_hex(&config.api_key_dpapi_hex).map_err(|_| -3)?)
    };
    let api_key_str = match api_key_guard.as_ref() {
        Some(g) => {
            let s = g.as_str().map_err(|_| -3)?.trim();
            if s.is_empty() && !is_local {
                return Err(-3);
            }
            s
        }
        None => "",
    };

    let model = if config.ai_model.is_empty() {
        "gpt-4o-mini"
    } else {
        config.ai_model.as_str()
    };
    let req_body = build_openai_request(model, kind, target_lang, source_text);

    let (status_code, resp_body) = winhttp_post_json(
        &parsed_url,
        api_key_str,
        req_body.as_bytes(),
        config.timeout_ms.max(500),
    )?;
    drop(api_key_guard);

    if !(200..300).contains(&status_code) {
        return Err(status_code as i32);
    }

    let body_str = std::str::from_utf8(&resp_body).map_err(|_| -4)?;
    let content = parse_openai_response(body_str).map_err(|_| -5)?;
    let trimmed = content.trim().to_owned();
    if trimmed.is_empty() {
        return Err(-5);
    }
    Ok(trimmed)
}

/// Parsed endpoint URL components for WinHTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub is_https: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// Parses an HTTPS URL (or loopback HTTP URL for local OpenAI-compatible runtimes/tests)
/// into `(is_https, host, port, path)`.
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
    if authority.is_empty() {
        return Err("endpoint URL missing host".to_owned());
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

    // Refuse plaintext HTTP to non-loopback hosts so API keys are never transmitted in the clear.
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

struct ZeroizingWideBuf(Vec<u16>);

impl Drop for ZeroizingWideBuf {
    fn drop(&mut self) {
        zeroize_u16_slice(&mut self.0);
    }
}

fn winhttp_post_json(
    url: &ParsedUrl,
    api_key: &str,
    body: &[u8],
    timeout_ms: i32,
) -> Result<(u32, Vec<u8>), i32> {
    let session = unsafe {
        WinHttpOpen(
            w!("DaimonIme/0.1"),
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

    // Construct headers in a wide buffer that is volatile-zeroed immediately after WinHttpAddRequestHeaders.
    {
        let mut header_wide: Vec<u16> = "Content-Type: application/json\r\n"
            .encode_utf16()
            .collect();
        let trimmed_key = api_key.trim();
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

/// Escapes a UTF-8 string into a JSON string literal body (without surrounding quotes).
pub fn json_escape(input: &str) -> String {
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

/// Builds an OpenAI-compatible `/v1/chat/completions` JSON request body without third-party crates.
pub fn build_openai_request(
    model: &str,
    kind: AuxKind,
    target_lang: &str,
    source_text: &str,
) -> String {
    let system_prompt = match kind {
        AuxKind::Translation => format!(
            "Translate the user's text concisely into {}. Reply with only the translated text.",
            target_lang
        ),
        AuxKind::Continuation => {
            "Continue the user's text briefly and naturally. Reply with only the continuation text."
                .to_owned()
        }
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

/// Extracts `choices[0].message.content` from an OpenAI-compatible JSON response body.
pub fn parse_openai_response(body: &str) -> Result<String, String> {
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

#[derive(Debug, Clone, PartialEq)]
enum JsonValue {
    Null,
    Bool(bool),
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
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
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
                Ok(JsonValue::Bool(true))
            }
            Some(b'f') => {
                self.expect_literal(b"false")?;
                Ok(JsonValue::Bool(false))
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

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '{'
        self.skip_ws();
        let mut pairs = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(pairs));
        }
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
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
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
                                // UTF-16 surrogate pair.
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

        // Access "a" so "b" becomes least recently used.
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
    fn json_escape_build_and_parse_unicode_and_escapes() {
        let req = build_openai_request(
            "gpt-4o-mini",
            AuxKind::Translation,
            "en",
            "他说:\"你好\"\n路径\\test\t!",
        );
        assert!(req.contains("\"model\":\"gpt-4o-mini\""));
        assert!(req.contains("\\\"你好\\\"\\n路径\\\\test\\t!"));
        // Request itself must be valid JSON.
        let mut parser = JsonParser::new(&req);
        let parsed = parser.parse_value().expect("request JSON should parse");
        assert_eq!(
            parsed.get_field("model").and_then(JsonValue::as_str),
            Some("gpt-4o-mini")
        );

        let resp = r#"{
            "id": "chatcmpl-123",
            "choices": [
                {
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "content": "He said: \"Hello\" \u4f60\u597d\nLine 2 \\ \uD83D\uDE80"
                    },
                    "finish_reason": "stop"
                }
            ]
        }"#;
        let extracted = parse_openai_response(resp).expect("parse OpenAI response");
        assert_eq!(extracted, "He said: \"Hello\" 你好\nLine 2 \\ 🚀");
    }

    #[test]
    fn url_parser_accepts_https_and_loopback_http_only() {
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

        let u2 = parse_endpoint_url("https://proxy.example.com:8443/custom/path?v=1").unwrap();
        assert_eq!(u2.port, 8443);
        assert_eq!(u2.path, "/custom/path?v=1");

        let u3 = parse_endpoint_url("http://127.0.0.1:11434/v1/chat/completions").unwrap();
        assert!(!u3.is_https);
        assert_eq!(u3.host, "127.0.0.1");
        assert_eq!(u3.port, 11434);

        // Plaintext HTTP to non-loopback hosts must be rejected.
        assert!(parse_endpoint_url("http://api.openai.com/v1/chat/completions").is_err());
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

        // Cache miss while offline_only == true must never hit network.
        let slot = provider.trigger(1, AuxKind::Translation, "世界", None);
        assert_eq!(slot.text, "离线模式");
        assert!(!slot.loading);
        // Notice rows must never be committed on second Tab.
        assert_eq!(provider.take_ready_commit(1, "世界"), None);

        // Cache hit works offline with 0ms / 0 token and is committable on second Tab.
        provider.insert_cache(AuxKind::Translation, "en", "你好", "Hello");
        let cached_slot = provider.trigger(1, AuxKind::Translation, "你好", None);
        assert_eq!(cached_slot.text, "Hello");
        assert_eq!(cached_slot.label, "Tab ↵ 译");
        assert!(!cached_slot.loading);
        assert_eq!(
            provider.take_ready_commit(1, "你好"),
            Some("Hello".to_owned())
        );
        // Already consumed once.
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
