// SPDX-License-Identifier: Apache-2.0
//! Dictionary merging, `.ddict` atomic compilation, habit store maintenance,
//! and fail-open session-scoped Named Pipe reload notification for `daimon-sync`.

use daimon_engine::{CompiledDict, HabitLoadReport, HabitStore, Lexicon};
use daimon_ipc::guids::{session_pipe_name, IPC_PIPE_NAME};
use daimon_ipc::protocol::{decode_frame, IpcRequest, IpcResponse, MAX_FRAME_LEN};
use std::fmt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows_core::PCWSTR;

/// Default filename for the active compiled dictionary snapshot inside `data_dir`.
pub const ACTIVE_SNAPSHOT_FILE: &str = "active.ddict";

/// Default frequency applied when a Rime text line omits the third column or has
/// an unparseable frequency token.
const DEFAULT_RIME_FREQ: i32 = 100;

/// Errors raised during compilation or snapshot persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileError {
    DictFormat(String),
    HabitIo(String),
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DictFormat(msg) => write!(f, "dictionary compile error: {msg}"),
            Self::HabitIo(msg) => write!(f, "habit store maintenance error: {msg}"),
        }
    }
}

impl std::error::Error for CompileError {}

/// Parsed single record from Rime plain-text, `.dict.yaml`, Sougou `.txt`, or CSV input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RimeRecord {
    pub word: String,
    pub pinyin: String,
    pub freq: i32,
}

/// A Chinese word line lacking explicit pinyin (e.g. `tencent.dict.yaml` or simple
/// custom `.txt` wordlists), annotated from single-character readings during compile.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingUnannotated {
    word: String,
    freq: i32,
}

/// Conservative cap applied to auto-annotated entries so explicit-pinyin entries win.
const AUTO_ANNOTATED_FREQ_CAP: i32 = 50_000;

/// Statistics returned after compiling and writing `active.ddict`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileReport {
    pub snapshot_path: PathBuf,
    pub starter_entries: usize,
    pub external_entries: usize,
    pub compiled_keys: usize,
    pub compiled_entries: usize,
    pub snapshot_bytes: usize,
}

/// Summary returned after running habit store maintenance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HabitMaintenanceReport {
    pub load_report: HabitLoadReport,
    pub learned_words: usize,
}

/// Result of notifying `daimon-daemon` over the session-scoped Named Pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyOutcome {
    Reloaded,
    DaemonUnavailable,
    ProtocolMismatch,
}

/// Parses Rime `.dict.yaml`, tab-separated `word\tpinyin[\tfreq]`, Sougou exported
/// `.txt` (`'ni'hao 你好`), and CSV (`word,pinyin[,freq]`) text.
#[cfg(test)]
pub fn parse_rime_text(text: &str) -> Vec<RimeRecord> {
    parse_dict_lines(text).0
}

fn parse_dict_lines(text: &str) -> (Vec<RimeRecord>, Vec<PendingUnannotated>) {
    let trimmed_bom = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut records = Vec::new();
    let mut unannotated = Vec::new();
    let mut in_yaml_header = false;

    for raw_line in trimmed_bom.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "---" {
            in_yaml_header = true;
            continue;
        }
        if line == "..." {
            in_yaml_header = false;
            continue;
        }
        if in_yaml_header {
            continue;
        }

        // Format 1: Sougou exported text (`'ni'hao 你好` or `'da'zi'xi'guan\t打字习惯`).
        if let Some(rest) = line.strip_prefix('\'') {
            if let Some(split_at) = rest.find(|c: char| c.is_whitespace()) {
                let raw_py = rest[..split_at].trim();
                let word = rest[split_at..].trim();
                let pinyin = raw_py.replace('\'', " ");
                if !word.is_empty() && has_pinyin_letters(&pinyin) {
                    records.push(RimeRecord {
                        word: word.to_owned(),
                        pinyin,
                        freq: DEFAULT_RIME_FREQ,
                    });
                }
            }
            continue;
        }

        // Format 2: Rime `.dict.yaml` / tab-separated (`word\tpinyin[\tfreq]` or `word[\tfreq]`).
        if line.contains('\t') {
            let mut cols = line.split('\t');
            let Some(word) = cols.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(col2) = cols.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            if has_pinyin_letters(col2) {
                let freq = cols
                    .next()
                    .map(str::trim)
                    .and_then(parse_freq_token)
                    .unwrap_or(DEFAULT_RIME_FREQ);
                records.push(RimeRecord {
                    word: word.to_owned(),
                    pinyin: col2.to_owned(),
                    freq,
                });
            } else if is_pure_cjk_phrase(word) {
                if let Some(freq) = parse_freq_token(col2) {
                    unannotated.push(PendingUnannotated {
                        word: word.to_owned(),
                        freq,
                    });
                }
            }
            continue;
        }

        // Format 3: CSV (`word,pinyin[,freq]`).
        if line.contains(',') {
            let mut cols = line.split(',');
            let Some(word) = cols.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(pinyin) = cols.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            if has_pinyin_letters(pinyin) {
                let freq = cols
                    .next()
                    .map(str::trim)
                    .and_then(parse_freq_token)
                    .unwrap_or(DEFAULT_RIME_FREQ);
                records.push(RimeRecord {
                    word: word.to_owned(),
                    pinyin: pinyin.to_owned(),
                    freq,
                });
            }
            continue;
        }

        // Format 4: Pinyin-less single Chinese word line (e.g. `tencent.dict.yaml` or plain wordlist).
        if is_pure_cjk_phrase(line) {
            unannotated.push(PendingUnannotated {
                word: line.to_owned(),
                freq: DEFAULT_RIME_FREQ,
            });
        }
    }

    (records, unannotated)
}

fn parse_freq_token(s: &str) -> Option<i32> {
    if s.ends_with('%') {
        None
    } else {
        s.parse::<u64>()
            .ok()
            .map(|v| v.min(i32::MAX as u64) as i32)
    }
}

fn is_pure_cjk_phrase(s: &str) -> bool {
    let mut len = 0usize;
    for ch in s.chars() {
        if !('\u{4E00}'..='\u{9FFF}').contains(&ch) && !('\u{3400}'..='\u{4DBF}').contains(&ch) {
            return false;
        }
        len += 1;
    }
    (2..=6).contains(&len)
}

/// Merges `Lexicon::starter()` base entries with all external Rime texts,
/// filters overly long entries (> 6 syllables), preserves up to 512 single-syllable
/// characters per key (keeping the full 8105 character table intact) and caps
/// multi-syllable buckets at the top 48 highest-frequency candidates for a compact
/// fast `.ddict` snapshot, writes a versioned `dict_<ts>.ddict` (avoiding Windows
/// mmap lock conflicts), updates `<data_dir>/active_dict.txt`, and best-effort
/// prunes old snapshots.
pub fn compile_and_write_snapshot(
    data_dir: &Path,
    extra_rime_texts: &[String],
) -> Result<CompileReport, CompileError> {
    let starter = Lexicon::starter();
    let starter_entries = starter.len();

    let mut external_records: Vec<RimeRecord> = Vec::new();
    let mut pending_unannotated: Vec<PendingUnannotated> = Vec::new();
    for text in extra_rime_texts {
        let is_extended_char_table = text.contains("41448.dict");
        let (recs, unann) = parse_dict_lines(text);
        for mut rec in recs {
            if rec.word.is_empty() {
                continue;
            }
            // Normalize pinyin BEFORE checking syllable count so compact >6-syllable entries are filtered.
            let Some((_compact, norm_syls)) = daimon_engine::dict_format::normalize_pinyin(&rec.pinyin) else {
                continue;
            };
            let syl_count = norm_syls.split_whitespace().count();
            if syl_count > 6 {
                continue;
            }
            // Prune ultra-rare 4-6 syllable tail noise to keep .ddict compact and fast.
            if syl_count >= 4 && rec.freq <= 10 {
                continue;
            }
            rec.pinyin = norm_syls;
            if is_extended_char_table && syl_count == 1 {
                // Keep 41448 rare characters strictly below primary 8105 chars on pages 1-3.
                rec.freq = rec.freq.min(5);
            }
            external_records.push(rec);
        }
        pending_unannotated.extend(unann);
    }

    // Build highest-frequency single-char reading map from starter + explicit single-char entries
    // to auto-annotate pinyin-less wordlists (e.g. tencent.dict.yaml or custom user .txt lists).
    if !pending_unannotated.is_empty() {
        let mut char_readings: std::collections::HashMap<char, (String, i32)> =
            std::collections::HashMap::new();
        for (py, word, score) in starter.iter_entries() {
            if word.chars().count() == 1 && !py.contains(' ') {
                let ch = word.chars().next().unwrap();
                let entry = char_readings.entry(ch).or_insert_with(|| (py.to_owned(), score));
                if score > entry.1 {
                    *entry = (py.to_owned(), score);
                }
            }
        }
        for rec in &external_records {
            if rec.word.chars().count() == 1 && rec.pinyin.split_whitespace().count() == 1 {
                let ch = rec.word.chars().next().unwrap();
                let py = rec.pinyin.trim().to_ascii_lowercase();
                let entry = char_readings
                    .entry(ch)
                    .or_insert_with(|| (py.clone(), rec.freq));
                if rec.freq > entry.1 {
                    *entry = (py, rec.freq);
                }
            }
        }
        for item in pending_unannotated {
            let mut syls = Vec::with_capacity(item.word.chars().count());
            let mut all_found = true;
            for ch in item.word.chars() {
                if let Some((py, _)) = char_readings.get(&ch) {
                    syls.push(py.as_str());
                } else {
                    all_found = false;
                    break;
                }
            }
            if all_found && (2..=6).contains(&syls.len()) {
                external_records.push(RimeRecord {
                    word: item.word,
                    pinyin: syls.join(" "),
                    freq: item.freq.min(AUTO_ANNOTATED_FREQ_CAP),
                });
            }
        }
    }
    let external_entries = external_records.len();

    // Compact per-key buckets for external records while preserving starter entries.
    let mut key_buckets: std::collections::HashMap<String, Vec<RimeRecord>> =
        std::collections::HashMap::new();
    for rec in external_records {
        let key: String = rec
            .pinyin
            .bytes()
            .filter(|b| b.is_ascii_alphabetic())
            .map(|b| b.to_ascii_lowercase() as char)
            .collect();
        if !key.is_empty() {
            key_buckets.entry(key).or_default().push(rec);
        }
    }
    let mut pruned_external: Vec<RimeRecord> = Vec::with_capacity(external_entries.min(240_000));
    for (_k, mut bucket) in key_buckets {
        let is_single_syllable = bucket
            .iter()
            .any(|r| r.pinyin.split_whitespace().count() == 1);
        let cap = if is_single_syllable { 512 } else { 48 };
        if bucket.len() > cap {
            bucket.sort_by(|a, b| b.freq.cmp(&a.freq));
            bucket.truncate(cap);
        }
        pruned_external.extend(bucket);
    }

    let merged_iter = starter
        .iter_entries()
        .map(|(pinyin, word, score)| (word, pinyin, score))
        .chain(
            pruned_external
                .iter()
                .map(|r| (r.word.as_str(), r.pinyin.as_str(), r.freq)),
        );

    let bytes = CompiledDict::compile_records(merged_iter);
    let validated =
        CompiledDict::from_bytes(bytes).map_err(|e| CompileError::DictFormat(e.to_string()))?;
    let view = validated.view();
    let compiled_keys = view.key_count();
    let compiled_entries = view.entry_count();
    let snapshot_bytes = validated.as_bytes().len();

    let ts_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let versioned_name = format!("dict_{ts_ms}.ddict");
    let snapshot_path = data_dir.join(&versioned_name);
    CompiledDict::write_atomic(&snapshot_path, validated.as_bytes())
        .map_err(|e| CompileError::DictFormat(e.to_string()))?;

    // Atomically update active_dict.txt pointer via flush + sync_all + MoveFileExW.
    let pointer_path = data_dir.join("active_dict.txt");
    let pointer_tmp = data_dir.join(format!("active_dict.txt.tmp.{}", std::process::id()));
    let write_ok = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&pointer_tmp)?;
        f.write_all(versioned_name.as_bytes())?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    if write_ok.is_ok() {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let src_w = HSTRING::from(pointer_tmp.as_os_str());
        let dst_w = HSTRING::from(pointer_path.as_os_str());
        if unsafe {
            MoveFileExW(
                &src_w,
                &dst_w,
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .is_err()
        {
            let _ = std::fs::remove_file(&pointer_tmp);
        }
    } else {
        let _ = std::fs::remove_file(&pointer_tmp);
    }

    Ok(CompileReport {
        snapshot_path,
        starter_entries,
        external_entries,
        compiled_keys,
        compiled_entries,
        snapshot_bytes,
    })
}

/// Removes stale versioned `dict_*.ddict` snapshots and legacy `active.ddict`
/// *after* the daemon has released its previous mmap handle via `ReloadSnapshot`.
pub fn cleanup_stale_snapshots(data_dir: &Path, active_snapshot_path: &Path) {
    let active_name = active_snapshot_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    for attempt in 0..3 {
        let mut any_locked = false;
        if let Ok(entries) = std::fs::read_dir(data_dir) {
            for entry in entries.flatten() {
                let fname = entry.file_name();
                let name = fname.to_string_lossy();
                if name != active_name
                    && (name == ACTIVE_SNAPSHOT_FILE
                        || (name.starts_with("dict_") && name.ends_with(".ddict")))
                {
                    if std::fs::remove_file(entry.path()).is_err() {
                        any_locked = true;
                    }
                }
            }
        }
        if !any_locked || attempt == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
}

/// Runs one maintenance pass over `<data_dir>/habits.dat`: fault-tolerantly loads
/// existing records and rewrites a clean compacted file atomically.
pub fn maintain_habits(data_dir: &Path) -> Result<HabitMaintenanceReport, CompileError> {
    let store = HabitStore::load_or_new(data_dir.to_path_buf());
    let load_report = store.load_report();
    let learned_words = store.learned_word_count();
    store
        .save()
        .map_err(|e| CompileError::HabitIo(e.to_string()))?;

    Ok(HabitMaintenanceReport {
        load_report,
        learned_words,
    })
}

/// Resolves the session-scoped Named Pipe path for the current Windows session,
/// falling back to `IPC_PIPE_NAME` only if `ProcessIdToSessionId` fails.
pub fn default_session_pipe_name() -> String {
    let pid = unsafe { GetCurrentProcessId() };
    let mut session_id = 0u32;
    if unsafe { ProcessIdToSessionId(pid, &mut session_id) }.is_ok() {
        session_pipe_name(session_id)
    } else {
        IPC_PIPE_NAME.to_owned()
    }
}

/// Connects to the daemon Named Pipe with `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`
/// and sends `IpcRequest::ReloadSnapshot { path }`.
///
/// Strictly fail-open: if the daemon is not running or rejects the connection,
/// returns `NotifyOutcome::DaemonUnavailable` without raising an error.
pub fn notify_daemon_reload(pipe_name: &str, snapshot_path: &Path) -> NotifyOutcome {
    let wide_name: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let raw_handle = unsafe {
        CreateFileW(
            PCWSTR(wide_name.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )
    };

    let handle = match raw_handle {
        Ok(h) if h != INVALID_HANDLE_VALUE && !h.is_invalid() => OwnedHandle(h),
        _ => return NotifyOutcome::DaemonUnavailable,
    };

    let req = IpcRequest::ReloadSnapshot {
        path: snapshot_path.to_string_lossy().into_owned(),
    };
    let Ok(frame) = req.encode_framed() else {
        return NotifyOutcome::ProtocolMismatch;
    };

    if !write_all(handle.0, &frame) {
        return NotifyOutcome::DaemonUnavailable;
    }

    let mut len_buf = [0u8; 4];
    if !read_exact(handle.0, &mut len_buf) {
        return NotifyOutcome::DaemonUnavailable;
    }
    let payload_len = u32::from_le_bytes(len_buf) as usize;
    if payload_len > MAX_FRAME_LEN {
        return NotifyOutcome::ProtocolMismatch;
    }

    let mut frame_buf = vec![0u8; 4 + payload_len];
    frame_buf[..4].copy_from_slice(&len_buf);
    if payload_len > 0 && !read_exact(handle.0, &mut frame_buf[4..]) {
        return NotifyOutcome::DaemonUnavailable;
    }

    let Ok((payload, _)) = decode_frame(&frame_buf) else {
        return NotifyOutcome::ProtocolMismatch;
    };
    match IpcResponse::decode(payload) {
        Ok(IpcResponse::Ok) => NotifyOutcome::Reloaded,
        _ => NotifyOutcome::ProtocolMismatch,
    }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn write_all(handle: HANDLE, data: &[u8]) -> bool {
    let mut written = 0usize;
    while written < data.len() {
        let mut chunk = 0u32;
        let ok = unsafe { WriteFile(handle, Some(&data[written..]), Some(&mut chunk), None) };
        if ok.is_err() || chunk == 0 {
            return false;
        }
        written = written.saturating_add(chunk as usize);
    }
    true
}

fn read_exact(handle: HANDLE, buf: &mut [u8]) -> bool {
    let mut total = 0usize;
    while total < buf.len() {
        let mut chunk = 0u32;
        let ok = unsafe { ReadFile(handle, Some(&mut buf[total..]), Some(&mut chunk), None) };
        if ok.is_err() || chunk == 0 {
            return false;
        }
        total = total.saturating_add(chunk as usize);
    }
    true
}

fn has_pinyin_letters(raw: &str) -> bool {
    raw.chars().any(|c| c.is_ascii_alphabetic() || c == 'ü' || c == 'Ü')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::core::HSTRING;
    use windows::Win32::Foundation::ERROR_PIPE_CONNECTED;
    use windows::Win32::Storage::FileSystem::{
        FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    fn temp_dir(tag: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "daimon_sync_compile_test_{}_{}_{}",
            std::process::id(),
            nonce,
            tag
        ))
    }

    #[test]
    fn parse_rime_text_skips_yaml_header_comments_and_malformed_lines() {
        let sample = "\u{FEFF}# Rime dictionary header\n\
---\n\
name: sample_dict\n\
version: \"2026.12\"\n\
sort: by_weight\n\
...\n\
\n\
# valid entries\n\
测试词条\tce shi ci tiao\t1200\n\
缺省频率\tque sheng pin lv\n\
非数字频率\tfei shu zi\t5%\n\
\n\
bad_line_without_tab\n\
\tonly_pinyin\t50\n\
纯标点词\t12345\t50\n";

        let records = parse_rime_text(sample);
        assert_eq!(records.len(), 3);
        assert_eq!(
            records[0],
            RimeRecord {
                word: "测试词条".to_owned(),
                pinyin: "ce shi ci tiao".to_owned(),
                freq: 1200,
            }
        );
        assert_eq!(records[1].word, "缺省频率");
        assert_eq!(records[1].freq, DEFAULT_RIME_FREQ);
        assert_eq!(records[2].word, "非数字频率");
        assert_eq!(records[2].freq, DEFAULT_RIME_FREQ);
    }

    #[test]
    fn merge_starter_and_rime_compiles_atomically_and_reads_back() {
        let dir = temp_dir("merge_ddict");
        let rime = "\
---\n\
name: custom_test\n\
...\n\
星河璀璨\txing he cui can\t2500\n\
云端同步\tyun duan tong bu\t1800\n";

        let report =
            compile_and_write_snapshot(&dir, &[rime.to_owned()]).expect("compile should succeed");
        assert!(report.snapshot_path.exists());
        assert_eq!(report.external_entries, 2);
        assert!(report.compiled_entries > report.starter_entries);

        let loaded = CompiledDict::from_file(&report.snapshot_path)
            .expect("CompiledDict::from_file should validate written snapshot");
        let view = loaded.view();

        let starter_hit = view.lookup_exact("nihao");
        assert!(starter_hit.iter().any(|e| e.word == "你好"));

        let custom_hit = view.lookup_exact("xinghecuican");
        assert_eq!(custom_hit.len(), 1);
        assert_eq!(custom_hit[0].word, "星河璀璨");
        assert_eq!(custom_hit[0].syllables, "xing he cui can");
        assert_eq!(custom_hit[0].freq, 2500);

        let initials_hit = view.lookup_initials("ydtb");
        assert!(initials_hit.iter().any(|e| e.word == "云端同步"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn maintain_habits_loads_corrupted_file_and_rewrites_cleanly() {
        let dir = temp_dir("habits_maint");
        fs::create_dir_all(&dir).unwrap();
        let raw_habits = "DMNHABIT1\n\
W\tdaimon\tdai mon\t守护灵\t920\n\
CORRUPTED_LINE_WITHOUT_FIELDS\n";
        fs::write(dir.join("habits.dat"), raw_habits).unwrap();

        let first = maintain_habits(&dir).expect("first habit maintenance should succeed");
        assert_eq!(first.load_report.loaded_records, 1);
        assert_eq!(first.load_report.skipped_corrupted_lines, 1);
        assert_eq!(first.learned_words, 1);

        let second = maintain_habits(&dir).expect("second habit maintenance should succeed");
        assert_eq!(second.load_report.loaded_records, 1);
        assert_eq!(second.load_report.skipped_corrupted_lines, 0);
        assert_eq!(second.learned_words, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn notify_daemon_reload_fails_open_when_unavailable_and_succeeds_with_pipe_server() {
        let missing_pipe = format!(
            r"\\.\pipe\DaimonSyncMissing_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let outcome = notify_daemon_reload(&missing_pipe, Path::new(r"C:\Temp\active.ddict"));
        assert_eq!(outcome, NotifyOutcome::DaemonUnavailable);

        // Spin up a single-shot local Named Pipe server to verify the exact IPC frame.
        let test_pipe = format!(
            r"\\.\pipe\DaimonSyncReloadTest_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let pipe_w = HSTRING::from(test_pipe.as_str());
        let server_handle = unsafe {
            CreateNamedPipeW(
                &pipe_w,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                MAX_FRAME_LEN as u32,
                MAX_FRAME_LEN as u32,
                0,
                None,
            )
        };
        assert_ne!(server_handle, INVALID_HANDLE_VALUE);
        let server_raw = server_handle.0 as isize;

        let server_thread = thread::spawn(move || {
            let pipe = HANDLE(server_raw as *mut std::ffi::c_void);
            let connected = match unsafe { ConnectNamedPipe(pipe, None) } {
                Ok(()) => true,
                Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
            };
            assert!(connected);

            let mut hdr = [0u8; 4];
            assert!(read_exact(pipe, &mut hdr));
            let len = u32::from_le_bytes(hdr) as usize;
            let mut body = vec![0u8; len];
            assert!(read_exact(pipe, &mut body));
            let req = IpcRequest::decode(&body).expect("valid IPC request");

            let resp = IpcResponse::Ok.encode_framed().unwrap();
            assert!(write_all(pipe, &resp));
            unsafe {
                let _ = FlushFileBuffers(pipe);
                let _ = DisconnectNamedPipe(pipe);
                let _ = CloseHandle(pipe);
            }
            req
        });

        let expected_path = Path::new(r"D:\DaimonData\active.ddict");
        let outcome = notify_daemon_reload(&test_pipe, expected_path);
        assert_eq!(outcome, NotifyOutcome::Reloaded);

        let received = server_thread.join().expect("server thread join");
        assert_eq!(
            received,
            IpcRequest::ReloadSnapshot {
                path: expected_path.to_string_lossy().into_owned()
            }
        );
    }

    #[test]
    fn single_syllable_bucket_preserves_more_than_24_characters() {
        let dir = std::env::temp_dir().join(format!(
            "daimon_sync_single_char_test_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");

        let mut lines = String::from("---\nname: test8105\n...\n");
        let mut expected_chars = Vec::new();
        for i in 0..40u32 {
            let ch = char::from_u32(0x4E20 + i).expect("cjk char");
            expected_chars.push(ch.to_string());
            lines.push_str(&format!("{ch}\tshi\t{}\n", 2000 - i * 10));
        }

        let report = compile_and_write_snapshot(&dir, &[lines]).expect("compile succeeds");
        let dict = CompiledDict::from_file(&report.snapshot_path).expect("load compiled dict");
        let view = dict.view();
        let mut found = Vec::new();
        view.visit_exact("shi", 256, |e| {
            found.push(e.word.to_owned());
        });
        for ch in &expected_chars {
            assert!(
                found.contains(ch),
                "expected single-char entry `{ch}` to survive compiler bucket cap (found {} entries)",
                found.len()
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_sougou_csv_and_auto_annotates_unannotated_wordlist() {
        let dir = temp_dir("multi_format");
        let char_table = "\
星\txing\t50000\n\
河\the\t50000\n\
舰\tjian\t30000\n\
队\tdui\t40000\n";
        let sougou = "'da'mo'wang 大魔王\n";
        let csv = "星云图,xing yun tu,2200\n";
        let plain = "星河舰队\n";

        let report = compile_and_write_snapshot(
            &dir,
            &[
                char_table.to_owned(),
                sougou.to_owned(),
                csv.to_owned(),
                plain.to_owned(),
            ],
        )
        .expect("compile multi format");
        let dict = CompiledDict::from_file(&report.snapshot_path).expect("load compiled");
        let view = dict.view();
        assert!(view.lookup_exact("damowang").iter().any(|e| e.word == "大魔王"));
        assert!(view.lookup_exact("xingyuntu").iter().any(|e| e.word == "星云图" && e.freq == 2200));
        assert!(view.lookup_exact("xinghejiandui").iter().any(|e| e.word == "星河舰队"));

        let _ = fs::remove_dir_all(&dir);
    }
}
