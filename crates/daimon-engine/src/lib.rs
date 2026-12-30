// SPDX-License-Identifier: Apache-2.0
//! Daimon IME core decoding engine (M1).

pub mod lexicon;
pub mod session;

pub use lexicon::{Lexicon, LexiconMatch};
pub use session::{InputSession, DEFAULT_PAGE_SIZE};

/// Supported input schemes for Daimon's decoding engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PinyinScheme {
    #[default]
    FullPinyin,
    Xiaohe,
    Ziranma,
    Microsoft,
}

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
    pub max_candidates: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            scheme: PinyinScheme::FullPinyin,
            fuzzy_pinyin: false,
            enable_typo_correction: true,
            max_candidates: 7,
        }
    }
}

/// Core engine holding the shared lexicon and configuration.
#[derive(Debug)]
pub struct Engine {
    config: EngineConfig,
    lexicon: std::sync::Arc<Lexicon>,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Self {
        Self {
            config,
            lexicon: std::sync::Arc::new(Lexicon::new()),
        }
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    pub fn lexicon(&self) -> std::sync::Arc<Lexicon> {
        std::sync::Arc::clone(&self.lexicon)
    }

    pub fn new_session(&self, initial_mode: daimon_ipc::protocol::InputMode) -> InputSession {
        InputSession::new(self.lexicon(), initial_mode)
    }

    /// Look up candidates for a pinyin query.
    pub fn query(&self, preedit: &str) -> Vec<Candidate> {
        self.lexicon
            .lookup(preedit)
            .into_iter()
            .take(self.config.max_candidates)
            .map(|m| Candidate {
                text: m.text,
                comment: None,
                score: m.score,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
