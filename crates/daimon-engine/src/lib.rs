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

/// Minimal M0 engine shell ready to host mmap dictionary + Viterbi + habit DB in M1/M2.
#[derive(Debug)]
pub struct Engine {
    config: EngineConfig,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// M0 placeholder lookup returning a deterministic stub candidate list.
    pub fn query_stub(&self, preedit: &str) -> Vec<Candidate> {
        let trimmed = preedit.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        vec![Candidate {
            text: trimmed.to_owned(),
            comment: Some("stub".to_owned()),
            score: 0,
        }]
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
        assert_eq!(engine.query_stub("").len(), 0);
        let cands = engine.query_stub("nihao");
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].text, "nihao");
    }
}
