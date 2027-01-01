// SPDX-License-Identifier: Apache-2.0
//! Lightweight pure-Rust user habit store supporting:
//! - Unigram frequency with exponential half-life time decay
//! - Bigram contextual frequency (`prev_word -> next_word`)
//! - Automatic word formation after repeated consecutive commits (>= 2)
//! - `Ctrl+Del` candidate demotion / permanent suppression
//! - Backspace-after-commit retraction penalty
//! - Custom non-C: data directory with atomic temporary-file writes and fault-tolerant loading

use crate::dict_format::{extract_initials, normalize_pinyin};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const HABIT_FILE_HEADER: &str = "DMNHABIT1";
const HABIT_FILE_NAME: &str = "habits.dat";

/// Default exponential decay half-life (14 days in seconds).
pub const DEFAULT_HALF_LIFE_SECS: f64 = 14.0 * 86_400.0;
/// Maximum time gap (seconds) for consecutive commits to be combined in auto word formation.
const AUTO_WORD_BURST_WINDOW_SECS: u64 = 30;
/// Maximum time window (seconds) for a trailing Backspace to retract the previous commit.
const RETRACTION_WINDOW_SECS: u64 = 4;
/// Minimum repeated observations required to promote an auto-formed phrase.
const AUTO_WORD_THRESHOLD: u32 = 2;
/// Maximum learned words retained to prevent unbounded growth & O(L) bloat.
const MAX_LEARNED_WORDS: usize = 2_000;
/// Maximum combined phrase length for auto word formation and segmented slang learning.
const MAX_PHRASE_CHARS: usize = 8;

static HABIT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Errors emitted by `HabitStore` persistence operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HabitError {
    NoDataDir,
    Io(String),
}

impl fmt::Display for HabitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDataDir => write!(f, "habit store is in-memory only (no data_dir configured)"),
            Self::Io(msg) => write!(f, "habit I/O error: {msg}"),
        }
    }
}

impl std::error::Error for HabitError {}

/// Diagnostics produced when loading a persisted habit file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HabitLoadReport {
    pub loaded_records: usize,
    pub skipped_corrupted_lines: usize,
}

/// Auto-formed or user-learned phrase indexed for first-class lattice lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedWord {
    pub compact_key: String,
    pub syllables: String,
    pub initials: String,
    pub word: String,
    pub freq: i32,
}

/// Metadata for the most recent commit to support backspace-after-commit retraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCommit {
    pub pinyin: String,
    pub syllables: String,
    pub text: String,
    pub prev_word: Option<String>,
    pub timestamp: u64,
    pub retracted: bool,
}

#[derive(Debug, Clone)]
struct UnigramRecord {
    count: f64,
    last_ts: u64,
    penalty: f64,
}

#[derive(Debug, Clone)]
struct BigramRecord {
    count: f64,
    last_ts: u64,
}

#[derive(Debug, Clone)]
struct RecentCommit {
    syllables: String,
    text: String,
    timestamp: u64,
}

/// Pure-Rust persistent user habit model.
#[derive(Debug, Clone)]
pub struct HabitStore {
    data_dir: Option<PathBuf>,
    half_life_secs: f64,
    unigrams: HashMap<(String, String), UnigramRecord>,
    bigrams: HashMap<(String, String), BigramRecord>,
    learned_words: HashMap<(String, String), LearnedWord>,
    learned_by_compact: HashMap<String, Vec<(String, String)>>,
    learned_by_initials: HashMap<String, Vec<(String, String)>>,
    pending_phrases: HashMap<(String, String), u32>,
    suppressed: HashSet<(String, String)>,
    recent_commits: Vec<RecentCommit>,
    last_commit: Option<LastCommit>,
    load_report: HabitLoadReport,
}

impl Default for HabitStore {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl HabitStore {
    /// Creates an in-memory-only habit store with no disk persistence.
    pub fn in_memory() -> Self {
        Self {
            data_dir: None,
            half_life_secs: DEFAULT_HALF_LIFE_SECS,
            unigrams: HashMap::new(),
            bigrams: HashMap::new(),
            learned_words: HashMap::new(),
            learned_by_compact: HashMap::new(),
            learned_by_initials: HashMap::new(),
            pending_phrases: HashMap::new(),
            suppressed: HashSet::new(),
            recent_commits: Vec::new(),
            last_commit: None,
            load_report: HabitLoadReport::default(),
        }
    }

    /// Creates a habit store bound to `data_dir` (e.g. a custom non-C: directory)
    /// and fault-tolerantly loads any existing `habits.dat`.
    pub fn load_or_new(data_dir: PathBuf) -> Self {
        let mut store = Self::in_memory();
        store.data_dir = Some(data_dir.clone());
        let path = data_dir.join(HABIT_FILE_NAME);
        if let Ok(raw_bytes) = fs::read(&path) {
            store.load_from_bytes(&raw_bytes);
        }
        store
    }

    /// Returns the configured data directory, if any.
    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    /// Sets the exponential decay half-life in seconds (clamped to >= 1.0).
    pub fn set_half_life_secs(&mut self, secs: f64) {
        self.half_life_secs = secs.max(1.0);
    }

    /// Returns the configured decay half-life in seconds.
    pub fn half_life_secs(&self) -> f64 {
        self.half_life_secs
    }

    /// Returns load diagnostics from the most recent disk load.
    pub fn load_report(&self) -> HabitLoadReport {
        self.load_report
    }

    /// Returns the most recent commit record, if any.
    pub fn last_commit(&self) -> Option<&LastCommit> {
        self.last_commit.as_ref()
    }

    /// Current Unix timestamp in seconds.
    pub fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    /// Records a committed word using the current wall-clock timestamp.
    pub fn record_commit(
        &mut self,
        pinyin: &str,
        syllables: &str,
        text: &str,
        prev_word: Option<&str>,
    ) {
        self.record_commit_at(pinyin, syllables, text, prev_word, Self::now_secs());
    }

    /// Records a committed word (Chinese, English, or mixed) at an explicit timestamp.
    pub fn record_commit_at(
        &mut self,
        pinyin: &str,
        syllables: &str,
        text: &str,
        prev_word: Option<&str>,
        now_secs: u64,
    ) {
        let text = text.trim();
        let char_len = text.chars().count();
        if text.is_empty()
            || char_len > 32
            || text.chars().any(|c| c.is_control() || c == '\t')
        {
            self.break_composition_chain();
            return;
        }

        // Pure ASCII / English / mixed identifier commit: store under lowercase key.
        if !contains_cjk(text) {
            let raw_key = pinyin.trim().to_ascii_lowercase();
            let fallback_key = text.to_ascii_lowercase();
            let key = if !raw_key.is_empty() && raw_key.is_ascii() {
                raw_key
            } else {
                fallback_key
            };
            self.record_english_commit(&key, text, now_secs);
            self.break_composition_chain();
            return;
        }

        let (compact_key, norm_syllables) = match normalize_pinyin(if syllables.is_empty() {
            pinyin
        } else {
            syllables
        }) {
            Some(pair) => pair,
            None => {
                self.break_composition_chain();
                return;
            }
        };

        // Re-selecting a previously suppressed word un-suppresses it.
        self.suppressed.remove(&(compact_key.clone(), text.to_owned()));

        // 1. Update unigram with decay.
        let uni = self
            .unigrams
            .entry((compact_key.clone(), text.to_owned()))
            .or_insert(UnigramRecord {
                count: 0.0,
                last_ts: now_secs,
                penalty: 0.0,
            });
        let factor = decay_factor(uni.last_ts, now_secs, self.half_life_secs);
        uni.count = uni.count * factor + 1.0;
        uni.penalty *= 0.35 * factor;
        uni.last_ts = now_secs;

        // 2. Promote 2..=8 char CJK phrases into learned_words only after >= 2 observations
        //    so one-off mis-segmentations never pollute candidate #1.
        let cjk_len = text.chars().count();
        if (2..=8).contains(&cjk_len) && !self.is_suppressed_compact(&compact_key, text) {
            let hits = self
                .pending_phrases
                .entry((norm_syllables.clone(), text.to_owned()))
                .or_insert(0);
            *hits = hits.saturating_add(1);
            if *hits >= AUTO_WORD_THRESHOLD {
                self.promote_learned_word_with_base(
                    &compact_key,
                    &norm_syllables,
                    text,
                    80_000,
                    now_secs,
                );
            }
        }

        // 3. Update bigram context (`prev_word -> text`) with decay.
        if let Some(prev) = prev_word.map(str::trim).filter(|s| !s.is_empty() && contains_cjk(s)) {
            let bi = self
                .bigrams
                .entry((prev.to_owned(), text.to_owned()))
                .or_insert(BigramRecord {
                    count: 0.0,
                    last_ts: now_secs,
                });
            let b_factor = decay_factor(bi.last_ts, now_secs, self.half_life_secs);
            bi.count = bi.count * b_factor + 1.0;
            bi.last_ts = now_secs;
        }

        // 4. Record last commit for potential backspace-after-commit retraction.
        self.last_commit = Some(LastCommit {
            pinyin: compact_key.clone(),
            syllables: norm_syllables.clone(),
            text: text.to_owned(),
            prev_word: prev_word.map(str::to_owned),
            timestamp: now_secs,
            retracted: false,
        });

        // 5. Auto word formation from consecutive short CJK commits in the same burst.
        self.update_auto_word_formation(&norm_syllables, text, now_secs);
    }

    /// Records a committed English or mixed-case token so repeated words rank higher.
    pub fn record_english_commit(&mut self, raw_lower: &str, text: &str, now_secs: u64) {
        let key = raw_lower.trim().to_ascii_lowercase();
        let text = text.trim();
        if key.is_empty()
            || text.is_empty()
            || key.chars().any(|c| c.is_control() || c == '\t')
            || text.chars().any(|c| c.is_control() || c == '\t')
        {
            return;
        }
        self.suppressed.remove(&(key.clone(), text.to_owned()));
        let uni = self
            .unigrams
            .entry((key.clone(), text.to_owned()))
            .or_insert(UnigramRecord {
                count: 0.0,
                last_ts: now_secs,
                penalty: 0.0,
            });
        let factor = decay_factor(uni.last_ts, now_secs, self.half_life_secs);
        uni.count = uni.count * factor + 1.0;
        uni.penalty *= factor;
        uni.last_ts = now_secs;

        self.last_commit = Some(LastCommit {
            pinyin: key,
            syllables: String::new(),
            text: text.to_owned(),
            prev_word: None,
            timestamp: now_secs,
            retracted: false,
        });
    }

    /// Returns learned English or mixed ASCII+CJK custom completions matching `prefix`
    /// (case-insensitive, min length 2). Even a single commit recalls immediately.
    pub fn lookup_english_prefix(
        &self,
        prefix: &str,
        now_secs: u64,
        limit: usize,
    ) -> Vec<(String, i32)> {
        let prefix_lower = prefix.trim().to_ascii_lowercase();
        if prefix_lower.len() < 2 || limit == 0 || !prefix_lower.is_ascii() {
            return Vec::new();
        }
        let mut matches: Vec<(bool, i32, usize, String)> = Vec::new();
        for ((key, word), rec) in &self.unigrams {
            if !key.is_ascii() || !key.starts_with(&prefix_lower) {
                continue;
            }
            // Match pure ASCII English tokens or mixed CJK+ASCII tokens stored under ASCII keys.
            if contains_cjk(word) && word.chars().all(|c| !c.is_ascii_alphanumeric()) {
                continue;
            }
            if self.is_suppressed_compact(key, word) {
                continue;
            }
            let factor = decay_factor(rec.last_ts, now_secs, self.half_life_secs);
            let eff_count = rec.count * factor;
            let eff_penalty = rec.penalty * factor;
            if eff_count <= 0.05 {
                continue;
            }
            let exact = key == &prefix_lower;
            let recency_bonus = if now_secs.saturating_sub(rec.last_ts) <= 86_400 {
                220
            } else if now_secs.saturating_sub(rec.last_ts) <= 7 * 86_400 {
                110
            } else {
                0
            };
            let score = ((eff_count.ln_1p() * 720.0).round() as i32)
                - ((eff_penalty * 200.0).round() as i32)
                + recency_bonus;
            matches.push((exact, score, key.len(), word.clone()));
        }
        matches.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.3.cmp(&b.3))
        });
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (_, score, _, word) in matches {
            if seen.insert(word.to_ascii_lowercase()) {
                out.push((word, score));
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }

    /// Promotes a phrase stitched deliberately across multiple segments in a single
    /// composition (e.g. niche slang or mixed `v我50` / `打cs`) so it recalls on the very
    /// next attempt while remaining fully suppressible via `Ctrl+Del`.
    pub fn record_segmented_phrase(
        &mut self,
        pinyin: &str,
        syllables: &str,
        text: &str,
        now_secs: u64,
    ) -> bool {
        let text = text.trim();
        let char_len = text.chars().count();
        if !(2..=MAX_PHRASE_CHARS).contains(&char_len)
            || text.chars().any(|c| c.is_control() || c == '\t')
        {
            return false;
        }
        let compact_raw = pinyin.trim().to_ascii_lowercase();
        let (compact_key, norm_syllables) = if !syllables.is_empty() {
            normalize_pinyin(syllables).unwrap_or_else(|| (compact_raw.clone(), syllables.trim().to_owned()))
        } else {
            normalize_pinyin(&compact_raw).unwrap_or_else(|| (compact_raw.clone(), compact_raw.clone()))
        };
        if compact_key.len() < 2 || self.is_suppressed_compact(&compact_key, text) {
            return false;
        }

        let uni = self
            .unigrams
            .entry((compact_key.clone(), text.to_owned()))
            .or_insert(UnigramRecord {
                count: 0.0,
                last_ts: now_secs,
                penalty: 0.0,
            });
        let factor = decay_factor(uni.last_ts, now_secs, self.half_life_secs);
        uni.count = uni.count * factor + 1.0;
        uni.penalty *= 0.35 * factor;
        uni.last_ts = now_secs;

        self.promote_learned_word_with_base(
            &compact_key,
            &norm_syllables,
            text,
            55_000,
            now_secs,
        );
        self.last_commit = Some(LastCommit {
            pinyin: compact_key,
            syllables: norm_syllables,
            text: text.to_owned(),
            prev_word: None,
            timestamp: now_secs,
            retracted: false,
        });
        true
    }

    /// Returns time-decayed habit boost for an English / mixed token.
    pub fn english_boost(&self, raw_lower: &str, text: &str, now_secs: u64) -> i32 {
        let key = raw_lower.trim().to_ascii_lowercase();
        let Some(rec) = self.unigrams.get(&(key, text.to_owned())) else {
            return 0;
        };
        let factor = decay_factor(rec.last_ts, now_secs, self.half_life_secs);
        let eff_count = rec.count * factor;
        let eff_penalty = rec.penalty * factor;
        let pos = (eff_count.ln_1p() * 680.0).round() as i32;
        let neg = (eff_penalty * 180.0).round() as i32;
        pos - neg
    }

    /// Explicitly observes a custom phrase; promotes it into `learned_words` once
    /// observed at least 2 times.
    pub fn record_custom_phrase(&mut self, pinyin: &str, text: &str, now_secs: u64) -> bool {
        let text = text.trim();
        let char_count = text.chars().count();
        if !(2..=MAX_PHRASE_CHARS).contains(&char_count) || !contains_cjk(text) {
            return false;
        }
        let Some((compact, syllables)) = normalize_pinyin(pinyin) else {
            return false;
        };
        if self.is_suppressed(&compact, text) {
            return false;
        }
        let hits = self
            .pending_phrases
            .entry((syllables.clone(), text.to_owned()))
            .or_insert(0);
        *hits = hits.saturating_add(1);
        if *hits >= AUTO_WORD_THRESHOLD {
            self.promote_learned_word(&compact, &syllables, text, now_secs);
            return true;
        }
        false
    }

    /// Retracts the previous commit if the user pressed Backspace immediately after
    /// committing it, reverting its unigram/bigram boost and applying a demotion penalty.
    pub fn record_backspace_retraction(&mut self) -> bool {
        self.record_backspace_retraction_at(Self::now_secs())
    }

    /// Deterministic timestamp variant of `record_backspace_retraction`.
    pub fn record_backspace_retraction_at(&mut self, now_secs: u64) -> bool {
        let Some(last) = self.last_commit.as_mut() else {
            return false;
        };
        if last.retracted {
            return false;
        }
        if now_secs.saturating_sub(last.timestamp) > RETRACTION_WINDOW_SECS {
            return false;
        }
        last.retracted = true;

        let pinyin = last.pinyin.clone();
        let text = last.text.clone();
        let prev_word = last.prev_word.clone();

        // Revert unigram increment and apply a gentle demotion penalty so mistakes do not float up
        // without killing normal high-frequency words.
        let uni = self
            .unigrams
            .entry((pinyin.clone(), text.clone()))
            .or_insert(UnigramRecord {
                count: 0.0,
                last_ts: now_secs,
                penalty: 0.0,
            });
        let factor = decay_factor(uni.last_ts, now_secs, self.half_life_secs);
        uni.count = (uni.count * factor - 1.0).max(0.0);
        uni.penalty = uni.penalty * factor + 0.6;
        uni.last_ts = now_secs;
        if uni.count <= 0.01 {
            self.remove_learned_word(&(pinyin, text.clone()));
        }

        // Revert bigram increment if applicable.
        if let Some(prev) = prev_word {
            if let Some(bi) = self.bigrams.get_mut(&(prev, text)) {
                let bf = decay_factor(bi.last_ts, now_secs, self.half_life_secs);
                bi.count = (bi.count * bf - 1.0).max(0.0);
                bi.last_ts = now_secs;
            }
        }

        // Prevent retracted text from participating in auto word formation.
        self.recent_commits.clear();
        true
    }

    /// Breaks the consecutive-commit chain (e.g. on punctuation, focus loss, or mode change).
    pub fn break_composition_chain(&mut self) {
        self.recent_commits.clear();
    }

    /// Clears the pending backspace-retraction window (e.g. when focus changes or user types new text).
    pub fn clear_retraction_window(&mut self) {
        self.last_commit = None;
    }

    /// Permanently demotes/deletes a candidate (`Ctrl+Del`) from learned words and
    /// suppresses it for future decoding under `pinyin`.
    pub fn demote_or_delete(&mut self, pinyin: &str, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let compact = normalize_pinyin(pinyin)
            .map(|(c, _)| c)
            .unwrap_or_else(|| pinyin.trim().to_ascii_lowercase());

        self.unigrams.remove(&(compact.clone(), text.to_owned()));
        self.remove_learned_word(&(compact.clone(), text.to_owned()));
        self.pending_phrases.retain(|(_, w), _| w != text);
        self.suppressed.insert((compact, text.to_owned()));

        if let Some(ref last) = self.last_commit {
            if last.text == text {
                self.last_commit = None;
            }
        }
    }

    /// Fast suppression lookup when `compact_key` is already normalized (avoids `split_syllables` DP).
    #[inline]
    pub fn is_suppressed_compact(&self, compact_key: &str, text: &str) -> bool {
        self.suppressed
            .contains(&(compact_key.to_owned(), text.to_owned()))
            || self.suppressed.contains(&(String::new(), text.to_owned()))
    }

    /// Returns true if `(pinyin, text)` has been suppressed via `demote_or_delete`.
    pub fn is_suppressed(&self, pinyin: &str, text: &str) -> bool {
        let is_already_compact = !pinyin.is_empty()
            && pinyin
                .bytes()
                .all(|b| b.is_ascii_lowercase());
        if is_already_compact {
            return self.is_suppressed_compact(pinyin, text);
        }
        let compact = normalize_pinyin(pinyin)
            .map(|(c, _)| c)
            .unwrap_or_else(|| pinyin.trim().to_ascii_lowercase());
        self.is_suppressed_compact(&compact, text)
    }

    /// Computes the time-decayed unigram score adjustment for `(pinyin, text)` at `now_secs`.
    /// Single-character CJK boosts and penalties are tightly capped so accidental backspaces
    /// or one-off selections never displace everyday high-frequency characters or multi-char words.
    pub fn unigram_boost(&self, pinyin: &str, text: &str, now_secs: u64) -> i32 {
        let compact = normalize_pinyin(pinyin)
            .map(|(c, _)| c)
            .unwrap_or_else(|| pinyin.trim().to_ascii_lowercase());
        let Some(rec) = self.unigrams.get(&(compact, text.to_owned())) else {
            return 0;
        };
        let factor = decay_factor(rec.last_ts, now_secs, self.half_life_secs);
        let eff_count = rec.count * factor;
        let eff_penalty = rec.penalty * factor;
        if text.chars().count() == 1 && contains_cjk(text) {
            let pos = ((eff_count.ln_1p() * 55.0).round() as i32).min(90);
            let neg = ((eff_penalty * 40.0).round() as i32).min(55);
            pos - neg
        } else {
            let pos = ((eff_count.ln_1p() * 190.0).round() as i32).min(450);
            let neg = ((eff_penalty * 140.0).round() as i32).min(260);
            pos - neg
        }
    }

    /// Computes the time-decayed bigram contextual boost for `prev_word -> next_word`.
    pub fn bigram_boost(&self, prev_word: &str, next_word: &str, now_secs: u64) -> i32 {
        if prev_word.is_empty() || next_word.is_empty() {
            return 0;
        }
        let Some(rec) = self
            .bigrams
            .get(&(prev_word.to_owned(), next_word.to_owned()))
        else {
            return 0;
        };
        let factor = decay_factor(rec.last_ts, now_secs, self.half_life_secs);
        let eff = rec.count * factor;
        (eff.ln_1p() * 340.0).round() as i32
    }

    /// Returns the highest-ranked learned successor words following `prev_word`.
    pub fn predict_next_words(
        &self,
        prev_word: &str,
        now_secs: u64,
        limit: usize,
    ) -> Vec<(String, i32)> {
        if prev_word.is_empty() || limit == 0 {
            return Vec::new();
        }
        let min_eff = if prev_word.chars().count() == 1 {
            1.15
        } else {
            0.65
        };
        let mut items: Vec<(String, i32)> = self
            .bigrams
            .iter()
            .filter(|((prev, next), _)| {
                prev == prev_word
                    && !self.suppressed.contains(&(String::new(), next.clone()))
                    && !self
                        .learned_by_compact
                        .values()
                        .flatten()
                        .any(|(c, w)| w == next && self.suppressed.contains(&(c.clone(), w.clone())))
            })
            .filter_map(|((_, next), rec)| {
                let factor = decay_factor(rec.last_ts, now_secs, self.half_life_secs);
                let eff = rec.count * factor;
                if eff < min_eff {
                    None
                } else {
                    Some((next.clone(), (eff.ln_1p() * 340.0).round() as i32))
                }
            })
            .collect();
        items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        items.truncate(limit);
        items
    }

    /// Looks up auto-formed / learned words matching an exact compact pinyin key (O(k) indexed).
    pub fn lookup_learned_exact(&self, compact_key: &str) -> Vec<&LearnedWord> {
        let Some(keys) = self.learned_by_compact.get(compact_key) else {
            return Vec::new();
        };
        let mut out: Vec<&LearnedWord> = keys
            .iter()
            .filter_map(|k| self.learned_words.get(k))
            .filter(|w| !self.is_suppressed_compact(&w.compact_key, &w.word))
            .collect();
        out.sort_by(|a, b| b.freq.cmp(&a.freq).then_with(|| a.word.cmp(&b.word)));
        out
    }

    /// Looks up auto-formed / learned words matching an exact initials sequence (O(k) indexed).
    pub fn lookup_learned_initials(&self, initials: &str) -> Vec<&LearnedWord> {
        let Some(keys) = self.learned_by_initials.get(initials) else {
            return Vec::new();
        };
        let mut out: Vec<&LearnedWord> = keys
            .iter()
            .filter_map(|k| self.learned_words.get(k))
            .filter(|w| !self.is_suppressed_compact(&w.compact_key, &w.word))
            .collect();
        out.sort_by(|a, b| b.freq.cmp(&a.freq).then_with(|| a.word.cmp(&b.word)));
        out
    }

    /// Returns true if any learned word has initials starting with `prefix`.
    pub fn has_learned_initials_prefix(&self, prefix: &str) -> bool {
        self.learned_by_initials.iter().any(|(init, keys)| {
            init.starts_with(prefix)
                && keys.iter().any(|k| {
                    self.learned_words
                        .get(k)
                        .is_some_and(|w| !self.is_suppressed_compact(&w.compact_key, &w.word))
                })
        })
    }

    /// Returns total count of learned/auto-formed words currently active.
    pub fn learned_word_count(&self) -> usize {
        self.learned_words.len()
    }

    /// Atomically persists the habit store to `<data_dir>/habits.dat`.
    pub fn save(&self) -> Result<(), HabitError> {
        let Some(ref dir) = self.data_dir else {
            return Err(HabitError::NoDataDir);
        };
        self.save_to_path(&dir.join(HABIT_FILE_NAME))
    }

    /// Atomically persists the habit store to an explicit file path.
    pub fn save_to_path(&self, path: &Path) -> Result<(), HabitError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| HabitError::Io(e.to_string()))?;
            }
        }

        let payload = self.serialize();
        let seq = HABIT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(HABIT_FILE_NAME);
        let tmp_path = path.with_file_name(format!("{file_name}.{pid}.{seq}.tmp"));

        let write_res = (|| -> Result<(), HabitError> {
            let mut f = File::create(&tmp_path).map_err(|e| HabitError::Io(e.to_string()))?;
            f.write_all(payload.as_bytes())
                .map_err(|e| HabitError::Io(e.to_string()))?;
            f.flush().map_err(|e| HabitError::Io(e.to_string()))?;
            f.sync_all().map_err(|e| HabitError::Io(e.to_string()))?;
            Ok(())
        })();

        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(HabitError::Io(err.to_string()));
        }

        Ok(())
    }

    fn update_auto_word_formation(&mut self, syllables: &str, text: &str, now_secs: u64) {
        // Expire stale commits outside the burst window.
        if let Some(prev) = self.recent_commits.last() {
            if now_secs.saturating_sub(prev.timestamp) > AUTO_WORD_BURST_WINDOW_SECS {
                self.recent_commits.clear();
            }
        }

        self.recent_commits.push(RecentCommit {
            syllables: syllables.to_owned(),
            text: text.to_owned(),
            timestamp: now_secs,
        });
        if self.recent_commits.len() > 6 {
            self.recent_commits.remove(0);
        }

        // Combine suffix windows of 2..=6 recent commits into candidate phrases (2..=8 CJK chars).
        let len = self.recent_commits.len();
        for start in 0..len.saturating_sub(1) {
            let slice = &self.recent_commits[start..len];
            let combined_text: String = slice.iter().map(|c| c.text.as_str()).collect();
            let char_count = combined_text.chars().count();
            if !(2..=MAX_PHRASE_CHARS).contains(&char_count) {
                continue;
            }
            let combined_syllables = slice
                .iter()
                .map(|c| c.syllables.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let _ = self.record_custom_phrase(&combined_syllables, &combined_text, now_secs);
        }
    }

    fn promote_learned_word(
        &mut self,
        compact_key: &str,
        syllables: &str,
        word: &str,
        now_secs: u64,
    ) {
        self.promote_learned_word_with_base(compact_key, syllables, word, 60_000, now_secs);
        let uni = self
            .unigrams
            .entry((compact_key.to_owned(), word.to_owned()))
            .or_insert(UnigramRecord {
                count: 0.0,
                last_ts: now_secs,
                penalty: 0.0,
            });
        uni.count += 1.0;
        uni.last_ts = now_secs;
    }

    fn promote_learned_word_with_base(
        &mut self,
        compact_key: &str,
        syllables: &str,
        word: &str,
        base_freq: i32,
        _now_secs: u64,
    ) {
        let map_key = (compact_key.to_owned(), word.to_owned());
        if !self.learned_words.contains_key(&map_key) && self.learned_words.len() >= MAX_LEARNED_WORDS {
            if let Some(evict_key) = self
                .learned_words
                .iter()
                .min_by_key(|(_, lw)| lw.freq)
                .map(|(k, _)| k.clone())
            {
                self.remove_learned_word(&evict_key);
            }
        }
        let initials = extract_initials(syllables);
        let is_new = !self.learned_words.contains_key(&map_key);
        let entry = self
            .learned_words
            .entry(map_key.clone())
            .or_insert_with(|| LearnedWord {
                compact_key: compact_key.to_owned(),
                syllables: syllables.to_owned(),
                initials: initials.clone(),
                word: word.to_owned(),
                freq: base_freq,
            });
        entry.freq = entry.freq.max(base_freq);
        entry.freq = entry.freq.saturating_add(60_000).min(2_500_000);
        if is_new {
            self.learned_by_compact
                .entry(compact_key.to_owned())
                .or_default()
                .push(map_key.clone());
            self.learned_by_initials
                .entry(initials)
                .or_default()
                .push(map_key);
        }
    }

    fn remove_learned_word(&mut self, key: &(String, String)) {
        if let Some(lw) = self.learned_words.remove(key) {
            if let Some(list) = self.learned_by_compact.get_mut(&lw.compact_key) {
                list.retain(|k| k != key);
                if list.is_empty() {
                    self.learned_by_compact.remove(&lw.compact_key);
                }
            }
            if let Some(list) = self.learned_by_initials.get_mut(&lw.initials) {
                list.retain(|k| k != key);
                if list.is_empty() {
                    self.learned_by_initials.remove(&lw.initials);
                }
            }
        }
    }

    fn rebuild_learned_indexes(&mut self) {
        self.learned_by_compact.clear();
        self.learned_by_initials.clear();
        for (k, lw) in &self.learned_words {
            self.learned_by_compact
                .entry(lw.compact_key.clone())
                .or_default()
                .push(k.clone());
            self.learned_by_initials
                .entry(lw.initials.clone())
                .or_default()
                .push(k.clone());
        }
    }

    fn serialize(&self) -> String {
        let mut out = String::new();
        out.push_str(HABIT_FILE_HEADER);
        out.push('\n');

        for ((py, word), rec) in &self.unigrams {
            if is_clean_field(py) && is_clean_field(word) {
                out.push_str(&format!(
                    "U\t{py}\t{word}\t{:.6}\t{}\t{:.6}\n",
                    rec.count, rec.last_ts, rec.penalty
                ));
            }
        }
        for ((prev, next), rec) in &self.bigrams {
            if is_clean_field(prev) && is_clean_field(next) {
                out.push_str(&format!(
                    "B\t{prev}\t{next}\t{:.6}\t{}\n",
                    rec.count, rec.last_ts
                ));
            }
        }
        for lw in self.learned_words.values() {
            if is_clean_field(&lw.compact_key)
                && is_clean_field(&lw.syllables)
                && is_clean_field(&lw.word)
            {
                out.push_str(&format!(
                    "W\t{}\t{}\t{}\t{}\n",
                    lw.compact_key, lw.syllables, lw.word, lw.freq
                ));
            }
        }
        for ((syl, word), hits) in &self.pending_phrases {
            if is_clean_field(syl) && is_clean_field(word) {
                out.push_str(&format!("P\t{syl}\t{word}\t{hits}\n"));
            }
        }
        for (py, word) in &self.suppressed {
            if is_clean_field(py) && is_clean_field(word) {
                out.push_str(&format!("S\t{py}\t{word}\n"));
            }
        }
        out
    }

    /// Fault-tolerant line-by-line parser: skips malformed, truncated, or non-UTF-8
    /// lines without ever panicking.
    pub fn load_from_bytes(&mut self, raw: &[u8]) {
        self.load_report = HabitLoadReport::default();
        let text = String::from_utf8_lossy(raw);
        let mut lines = text.lines();

        let Some(first) = lines.next() else {
            return;
        };
        if first.trim() != HABIT_FILE_HEADER {
            self.load_report.skipped_corrupted_lines += 1;
            // Still attempt to parse remaining lines in case header was partially corrupted.
        }

        for line in lines {
            let trimmed = line.trim_end_matches('\r');
            if trimmed.is_empty() {
                continue;
            }
            let parts: Vec<&str> = trimmed.split('\t').collect();
            let parsed = match parts.as_slice() {
                ["U", py, word, count_s, ts_s, pen_s] => {
                    match (
                        count_s.parse::<f64>(),
                        ts_s.parse::<u64>(),
                        pen_s.parse::<f64>(),
                    ) {
                        (Ok(count), Ok(last_ts), Ok(penalty))
                            if count.is_finite() && penalty.is_finite() && !word.is_empty() =>
                        {
                            self.unigrams.insert(
                                ((*py).to_owned(), (*word).to_owned()),
                                UnigramRecord {
                                    count: count.max(0.0),
                                    last_ts,
                                    penalty: penalty.max(0.0),
                                },
                            );
                            true
                        }
                        _ => false,
                    }
                }
                ["B", prev, next, count_s, ts_s] => {
                    match (count_s.parse::<f64>(), ts_s.parse::<u64>()) {
                        (Ok(count), Ok(last_ts))
                            if count.is_finite() && !prev.is_empty() && !next.is_empty() =>
                        {
                            self.bigrams.insert(
                                ((*prev).to_owned(), (*next).to_owned()),
                                BigramRecord {
                                    count: count.max(0.0),
                                    last_ts,
                                },
                            );
                            true
                        }
                        _ => false,
                    }
                }
                ["W", compact, syllables, word, freq_s] => match freq_s.parse::<i32>() {
                    Ok(freq) if !compact.is_empty() && !word.is_empty() => {
                        let initials = extract_initials(syllables);
                        self.learned_words.insert(
                            ((*compact).to_owned(), (*word).to_owned()),
                            LearnedWord {
                                compact_key: (*compact).to_owned(),
                                syllables: (*syllables).to_owned(),
                                initials,
                                word: (*word).to_owned(),
                                freq,
                            },
                        );
                        true
                    }
                    _ => false,
                },
                ["P", syllables, word, hits_s] => match hits_s.parse::<u32>() {
                    Ok(hits) if !syllables.is_empty() && !word.is_empty() => {
                        self.pending_phrases
                            .insert(((*syllables).to_owned(), (*word).to_owned()), hits);
                        true
                    }
                    _ => false,
                },
                ["S", py, word] if !word.is_empty() => {
                    self.suppressed.insert(((*py).to_owned(), (*word).to_owned()));
                    true
                }
                _ => false,
            };

            if parsed {
                self.load_report.loaded_records += 1;
            } else {
                self.load_report.skipped_corrupted_lines += 1;
            }
        }

        // Self-heal legacy habits.dat entries on load:
        // 1) Clamp single-char CJK retraction penalty so old backspaces never bury common chars.
        // 2) Re-scale legacy 0..1500 learned_word frequencies to the log10 corpus scale only when
        //    backed by a positive unigram count; keep unbacked accidental phrases conservative.
        for ((_, word), rec) in &mut self.unigrams {
            if word.chars().count() == 1 && contains_cjk(word) && rec.penalty > 0.6 {
                rec.penalty = 0.6;
            }
        }
        for ((compact, word), lw) in &mut self.learned_words {
            if lw.freq <= 1_500 {
                let backed = self
                    .unigrams
                    .get(&(compact.clone(), word.clone()))
                    .is_some_and(|u| u.count >= 1.0);
                lw.freq = if backed {
                    ((lw.freq.max(100) as i64) * 80).min(120_000) as i32
                } else {
                    2_000
                };
            }
        }
        // Cap learned_words on load by keeping the highest-frequency entries.
        if self.learned_words.len() > MAX_LEARNED_WORDS {
            let mut entries: Vec<((String, String), i32)> = self
                .learned_words
                .iter()
                .map(|(k, lw)| (k.clone(), lw.freq))
                .collect();
            entries.sort_by_key(|a| std::cmp::Reverse(a.1));
            for (k, _) in entries.into_iter().skip(MAX_LEARNED_WORDS) {
                self.learned_words.remove(&k);
            }
        }
        self.rebuild_learned_indexes();
    }
}

fn decay_factor(last_ts: u64, now_secs: u64, half_life_secs: f64) -> f64 {
    let elapsed = now_secs.saturating_sub(last_ts) as f64;
    if elapsed <= 0.0 {
        1.0
    } else {
        0.5_f64.powf(elapsed / half_life_secs)
    }
}

fn is_clean_field(s: &str) -> bool {
    !s.contains('\t') && !s.contains('\n') && !s.contains('\r')
}

fn contains_cjk(s: &str) -> bool {
    s.chars()
        .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c) || ('\u{3400}'..='\u{4DBF}').contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "daimon_habit_test_{}_{}_{}",
            std::process::id(),
            nanos,
            name
        ))
    }

    #[test]
    fn unigram_boost_decays_with_exponential_half_life() {
        let mut store = HabitStore::in_memory();
        store.set_half_life_secs(1000.0);

        store.record_commit_at("nihao", "ni hao", "拟好", None, 10_000);
        store.record_commit_at("nihao", "ni hao", "拟好", None, 10_001);

        let boost_now = store.unigram_boost("nihao", "拟好", 10_001);
        let boost_after_one_hl = store.unigram_boost("nihao", "拟好", 11_001);
        let boost_after_three_hl = store.unigram_boost("nihao", "拟好", 13_001);

        assert!(boost_now > boost_after_one_hl);
        assert!(boost_after_one_hl > boost_after_three_hl);
        assert!(boost_after_three_hl > 0);
    }

    #[test]
    fn bigram_context_boosts_expected_successor() {
        let mut store = HabitStore::in_memory();
        store.record_commit_at("shijie", "shi jie", "世界", Some("你好"), 5_000);
        store.record_commit_at("shijie", "shi jie", "世界", Some("你好"), 5_010);

        let boost = store.bigram_boost("你好", "世界", 5_020);
        let unrelated = store.bigram_boost("谢谢", "世界", 5_020);
        assert!(boost > 200);
        assert_eq!(unrelated, 0);
    }

    #[test]
    fn auto_word_formation_requires_two_observations_and_boosts_repeats() {
        let mut store = HabitStore::in_memory();
        // First time typing "大" + "明" consecutively arms pending phrase without polluting learned_words.
        store.record_commit_at("da", "da", "大", None, 1_000);
        store.record_commit_at("ming", "ming", "明", Some("大"), 1_002);
        assert!(store.lookup_learned_exact("daming").is_empty());

        store.break_composition_chain();

        // Second time promotes it into learned_words on the corpus scale.
        store.record_commit_at("da", "da", "大", None, 2_000);
        store.record_commit_at("ming", "ming", "明", Some("大"), 2_002);
        let learned = store.lookup_learned_exact("daming");
        assert_eq!(learned.len(), 1);
        assert_eq!(learned[0].word, "大明");
        assert_eq!(learned[0].initials, "dm");
        let freq1 = learned[0].freq;

        store.break_composition_chain();

        // Third time boosts frequency further.
        store.record_commit_at("da", "da", "大", None, 3_000);
        store.record_commit_at("ming", "ming", "明", Some("大"), 3_002);
        let learned2 = store.lookup_learned_exact("daming");
        assert_eq!(learned2.len(), 1);
        assert!(learned2[0].freq > freq1);
    }

    #[test]
    fn single_char_penalty_is_capped_and_legacy_habits_self_heal() {
        let mut store = HabitStore::in_memory();
        store.load_from_bytes(
            b"DMNHABIT1\nU\tshi\t\xe6\x98\xaf\t2.0\t1000\t5.0\nW\tdazi\tda zi\t\xe6\x89\x93\xe5\xad\x97\t980\nU\tdazi\t\xe6\x89\x93\xe5\xad\x97\t2.0\t1000\t0.0\nW\tacc\ta c\t\xe5\x81\xb6\xe5\x8f\x91\t540\n",
        );
        let boost = store.unigram_boost("shi", "是", 1001);
        assert!(boost > -55, "single-char penalty must stay capped, got {boost}");
        assert_eq!(store.lookup_learned_exact("dazi")[0].freq, 78_400);
        assert_eq!(store.lookup_learned_exact("acc")[0].freq, 2_000);
    }

    #[test]
    fn english_commit_is_recorded_and_boosted() {
        let mut store = HabitStore::in_memory();
        store.record_commit_at("github", "", "GitHub", None, 5_000);
        assert!(store.english_boost("github", "GitHub", 5_005) > 0);
        assert_eq!(store.english_boost("github", "gitlab", 5_005), 0);
    }

    #[test]
    fn english_prefix_autocomplete_recalls_after_single_commit() {
        let mut store = HabitStore::in_memory();
        store.record_english_commit("antigravity", "Antigravity", 1_000);
        let hits = store.lookup_english_prefix("antigr", 1_010, 5);
        assert_eq!(hits.first().map(|(w, _)| w.as_str()), Some("Antigravity"));
        assert!(store.lookup_english_prefix("a", 1_010, 5).is_empty());
        store.demote_or_delete("antigravity", "Antigravity");
        assert!(store.lookup_english_prefix("antigr", 1_010, 5).is_empty());
    }

    #[test]
    fn segmented_slang_phrase_promoted_immediately_and_suppressible() {
        let mut store = HabitStore::in_memory();
        let promoted = store.record_segmented_phrase(
            "zundujiadu",
            "zun du jia du",
            "尊嘟假嘟",
            2_000,
        );
        assert!(promoted);
        assert_eq!(store.lookup_learned_exact("zundujiadu").len(), 1);
        store.demote_or_delete("zundujiadu", "尊嘟假嘟");
        assert!(store.lookup_learned_exact("zundujiadu").is_empty());
    }

    #[test]
    fn demote_or_delete_suppresses_and_removes_learned_word() {
        let mut store = HabitStore::in_memory();
        assert!(!store.record_custom_phrase("da ming", "大明", 100));
        assert!(store.record_custom_phrase("da ming", "大明", 101));
        assert_eq!(store.lookup_learned_exact("daming").len(), 1);

        store.demote_or_delete("daming", "大明");
        assert!(store.is_suppressed("daming", "大明"));
        assert!(store.lookup_learned_exact("daming").is_empty());
    }

    #[test]
    fn backspace_after_commit_reverts_boost_and_applies_demotion_penalty() {
        let mut store = HabitStore::in_memory();
        store.record_commit_at("nihao", "ni hao", "拟好", Some("我"), 1_000);
        assert!(store.unigram_boost("nihao", "拟好", 1_001) > 0);
        assert!(store.bigram_boost("我", "拟好", 1_001) > 0);

        // User immediately presses Backspace to undo the wrong candidate.
        assert!(store.record_backspace_retraction_at(1_002));
        // Second Backspace for multi-char word should not double-penalize.
        assert!(!store.record_backspace_retraction_at(1_003));

        // Net boost is now negative (actively demoted).
        assert!(store.unigram_boost("nihao", "拟好", 1_004) < 0);
        assert_eq!(store.bigram_boost("我", "拟好", 1_004), 0);
    }

    #[test]
    fn atomic_save_and_fault_tolerant_load_handle_corrupt_files() {
        let dir = temp_dir("persist");
        let mut store = HabitStore::load_or_new(dir.clone());
        store.record_commit_at("zhongwen", "zhong wen", "中文", None, 9_000);
        store.demote_or_delete("nihao", "泥号");
        store.save().expect("atomic save succeeds");

        // Reload cleanly
        let reloaded = HabitStore::load_or_new(dir.clone());
        assert!(reloaded.unigram_boost("zhongwen", "中文", 9_005) > 0);
        assert!(reloaded.is_suppressed("nihao", "泥号"));

        // Corrupt the file with garbage + binary bytes + a valid trailing line
        let path = dir.join(HABIT_FILE_NAME);
        let mut corrupt = b"BAD_HEADER\nU\tbroken\tline\n\xFF\xFE\x00garbage\n".to_vec();
        corrupt.extend_from_slice(b"S\tnihao\t\xe6\xb3\xa5\xe5\x8f\xb7\n");
        fs::write(&path, &corrupt).expect("write corrupt test file");

        let recovered = HabitStore::load_or_new(dir.clone());
        assert!(recovered.load_report().skipped_corrupted_lines >= 3);
        assert!(recovered.is_suppressed("nihao", "泥号"));

        let _ = fs::remove_dir_all(&dir);
    }
}
