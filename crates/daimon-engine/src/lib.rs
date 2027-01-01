// SPDX-License-Identifier: Apache-2.0
//! Daimon IME core decoding engine (M2).

pub mod alt_schemes;
pub mod decoder;
pub mod dict_format;
pub mod english;
pub mod game_profile;
pub mod habits;
pub mod lexicon;
pub mod quick_tools;
pub mod scheme;
pub mod session;
pub mod symbols_fonts;

pub use alt_schemes::{compose_korean_2set, load_optional_wubi_table, romaji_to_hiragana};
pub use decoder::{DecodeResult, DecodedCandidate, DecoderConfig, FuzzyConfig, LatticeDecoder};
pub use dict_format::{
    CompiledDict, DictEntry, DictFormatError, DictView, DICT_MAGIC, DICT_VERSION,
};
pub use english::{is_english_exact, lookup_english_exact, lookup_english_prefix, looks_like_english};
pub use game_profile::{GameProfile, GameProfileRegistry};
pub use habits::{HabitError, HabitLoadReport, HabitStore, LastCommit, LearnedWord};
pub use lexicon::{Lexicon, LexiconMatch};
pub use quick_tools::{current_local_time, date_time_candidates, decode_calculator, eval_calculator, LocalDateTime};
pub use scheme::PinyinScheme;
pub use session::{is_url_or_email, InputSession, DEFAULT_PAGE_SIZE};
pub use symbols_fonts::{decode_slash_command, transform_special_font, SpecialFontStyle};

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    pub comment: Option<String>,
    pub score: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    pub scheme: PinyinScheme,
    pub fuzzy_pinyin: bool,
    pub enable_typo_correction: bool,
    pub mixed_english: bool,
    pub chinese_punctuation: bool,
    pub special_font: SpecialFontStyle,
    pub max_candidates: usize,
    pub auto_cn_en_space: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            scheme: PinyinScheme::FullPinyin,
            fuzzy_pinyin: false,
            enable_typo_correction: true,
            mixed_english: true,
            chinese_punctuation: true,
            special_font: SpecialFontStyle::Normal,
            max_candidates: 7,
            auto_cn_en_space: false,
        }
    }
}

/// Core engine holding the shared dictionary snapshot, user habit store, and configuration.
#[derive(Debug)]
pub struct Engine {
    config: RwLock<EngineConfig>,
    fuzzy: RwLock<FuzzyConfig>,
    lexicon: Arc<Lexicon>,
    dict: Arc<RwLock<Arc<CompiledDict>>>,
    habits: Arc<Mutex<HabitStore>>,
}

impl Engine {
    /// Creates an engine with the built-in compiled starter dictionary and in-memory habit store.
    pub fn new(config: EngineConfig) -> Self {
        let fuzzy = FuzzyConfig::from_flags(config.fuzzy_pinyin, config.enable_typo_correction);
        Self {
            config: RwLock::new(config),
            fuzzy: RwLock::new(fuzzy),
            lexicon: Arc::new(Lexicon::starter()),
            dict: Arc::new(RwLock::new(session::starter_compiled_dict())),
            habits: Arc::new(Mutex::new(HabitStore::in_memory())),
        }
    }

    /// Creates an engine storing persistent user habits in a custom directory (e.g. non-C: drive).
    pub fn with_data_dir(config: EngineConfig, data_dir: PathBuf) -> Self {
        alt_schemes::load_optional_wubi_table(&data_dir);
        let fuzzy = FuzzyConfig::from_flags(config.fuzzy_pinyin, config.enable_typo_correction);
        Self {
            config: RwLock::new(config),
            fuzzy: RwLock::new(fuzzy),
            lexicon: Arc::new(Lexicon::starter()),
            dict: Arc::new(RwLock::new(session::starter_compiled_dict())),
            habits: Arc::new(Mutex::new(HabitStore::load_or_new(data_dir))),
        }
    }

    /// Overrides the fine-grained fuzzy-pinyin configuration on this engine.
    pub fn with_fuzzy_config(self, fuzzy: FuzzyConfig) -> Self {
        if let Ok(mut g) = self.fuzzy.write() {
            *g = fuzzy;
        }
        self
    }

    pub fn config(&self) -> EngineConfig {
        self.config.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn fuzzy_config(&self) -> FuzzyConfig {
        self.fuzzy.read().map(|g| *g).unwrap_or_default()
    }

    /// Hot-updates engine scheme, fuzzy, typo correction, and mixed-English settings.
    pub fn update_config(&self, config: EngineConfig) {
        let fuzzy = FuzzyConfig::from_flags(config.fuzzy_pinyin, config.enable_typo_correction);
        if let Ok(mut g) = self.config.write() {
            *g = config;
        }
        if let Ok(mut g) = self.fuzzy.write() {
            *g = fuzzy;
        }
    }

    pub fn lexicon(&self) -> Arc<Lexicon> {
        Arc::clone(&self.lexicon)
    }

    /// Returns the currently active read-only `.ddict` snapshot.
    pub fn dict(&self) -> Arc<CompiledDict> {
        Arc::clone(&self.dict.read().expect("dict rwlock poisoned"))
    }

    /// Returns the shared user habit store.
    pub fn habits(&self) -> Arc<Mutex<HabitStore>> {
        Arc::clone(&self.habits)
    }

    /// Hot-reloads the active dictionary from raw `.ddict` binary bytes.
    pub fn load_dict_bytes(&self, bytes: Vec<u8>) -> Result<(), DictFormatError> {
        let compiled = Arc::new(CompiledDict::from_bytes(bytes)?);
        let mut guard = self.dict.write().expect("dict rwlock poisoned");
        *guard = compiled;
        Ok(())
    }

    /// Hot-reloads the active dictionary from a `.ddict` file on disk.
    pub fn load_dict_file(&self, path: &Path) -> Result<(), DictFormatError> {
        let compiled = Arc::new(CompiledDict::from_file(path)?);
        let mut guard = self.dict.write().expect("dict rwlock poisoned");
        *guard = compiled;
        Ok(())
    }

    /// Atomically persists the user habit store to disk (requires `with_data_dir`).
    pub fn save_habits(&self) -> Result<(), HabitError> {
        let guard = self.habits.lock().expect("habits mutex poisoned");
        guard.save()
    }

    pub fn decoder_config(&self) -> DecoderConfig {
        let cfg = self.config();
        let fuzzy = self.fuzzy_config();
        DecoderConfig {
            scheme: cfg.scheme,
            fuzzy,
            enable_typo_correction: cfg.enable_typo_correction,
            mixed_english: cfg.mixed_english,
            chinese_punctuation: cfg.chinese_punctuation,
            special_font: cfg.special_font,
            max_candidates: cfg.max_candidates,
        }
    }

    pub fn new_session(&self, initial_mode: daimon_ipc::protocol::InputMode) -> InputSession {
        let mut session = InputSession::with_engine(
            self.lexicon(),
            Arc::clone(&self.dict),
            Arc::clone(&self.habits),
            self.decoder_config(),
            initial_mode,
        );
        session.set_auto_cn_en_space(self.config().auto_cn_en_space);
        session
    }

    /// Decodes a preedit string into full `DecodeResult` (candidates + formatted preedit).
    pub fn decode(&self, preedit: &str) -> DecodeResult {
        let dict_arc = self.dict();
        let view = dict_arc.view();
        let habits_guard = self.habits.lock().ok();
        LatticeDecoder::decode(
            &view,
            habits_guard.as_deref(),
            None,
            preedit,
            HabitStore::now_secs(),
            &self.decoder_config(),
        )
    }

    /// Look up candidates for a pinyin query.
    pub fn query(&self, preedit: &str) -> Vec<Candidate> {
        let max_cands = self.config().max_candidates;
        self.decode(preedit)
            .candidates
            .into_iter()
            .take(max_cands)
            .map(|m| Candidate {
                text: m.text,
                comment: m.comment,
                score: m.score,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn default_config_uses_full_pinyin_and_typo_correction() {
        let engine = Engine::new(EngineConfig::default());
        assert_eq!(engine.config().scheme, PinyinScheme::FullPinyin);
        assert!(engine.config().enable_typo_correction);
        assert_eq!(engine.query("").len(), 0);
        let cands = engine.query("nihao");
        assert!(!cands.is_empty());
        assert_eq!(cands[0].text, "你好");
    }

    #[test]
    fn engine_hot_reloads_dict_bytes_and_persists_habits_in_custom_dir() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("daimon_engine_test_{}_{}", std::process::id(), nanos));

        let engine = Engine::with_data_dir(EngineConfig::default(), dir.clone());
        let custom_rime = "大明引擎\tda ming yin qing\t1000\n";
        let bytes = CompiledDict::compile_rime_text(custom_rime).expect("compile custom dict");
        engine.load_dict_bytes(bytes).expect("hot reload bytes");

        let cands = engine.query("dmyq");
        assert!(!cands.is_empty());
        assert_eq!(cands[0].text, "大明引擎");

        {
            let habits_arc = engine.habits();
            let mut h = habits_arc.lock().unwrap();
            h.record_commit_at("damingyinqing", "da ming yin qing", "大明引擎", None, 1_000);
        }
        engine.save_habits().expect("save habits");

        let engine2 = Engine::with_data_dir(EngineConfig::default(), dir.clone());
        assert!(
            engine2
                .habits()
                .lock()
                .unwrap()
                .unigram_boost("damingyinqing", "大明引擎", 1_005)
                > 0
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
