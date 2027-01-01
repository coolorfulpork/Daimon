// SPDX-License-Identifier: Apache-2.0
//! Unified Syllable Lattice + Viterbi / Beam Search decoder.
//!
//! Jointly scores full pinyin, Shuangpin (Xiaohe/Ziranma/Microsoft), initialisms,
//! mixed full+abbreviated input (`nh`, `nhao`, `jiuzd`, `yxlm`, `zhonjy`),
//! typo corrections (QWERTY neighbor replacement, adjacent transposition,
//! duplicate-letter collapse), configurable fuzzy pinyin, missing trailing `g`,
//! and `HabitStore` unigram/bigram/learned-word signals in a single lattice.

use crate::dict_format::DictView;
use crate::english::{lookup_english_exact, lookup_english_prefix, looks_like_english};
use crate::habits::HabitStore;
use crate::scheme::{
    decode_shuangpin_pair, is_valid_syllable, lookup_valid_syllable, shuangpin_initial_candidates,
    PinyinScheme,
};
use std::collections::HashMap;

const MAX_WORD_SYLLABLES: usize = 6;
const BEAM_WIDTH: usize = 16;
const MAX_TOKENS_PER_POS: usize = 18;
const MAX_ENTRIES_PER_EDGE: usize = 8;

// Unified lattice negative log-cost constants (higher / less-negative is better).
// Every word edge pays `-WORD_BOUNDARY_COST` once so true multi-char dictionary words
// naturally beat fragmented single-char paths without squaring syllable costs.
const WORD_BOUNDARY_COST: i32 = 960;
const PENALTY_DIGRAPH_ABBREV: i32 = -30;
const PENALTY_SINGLE_ABBREV: i32 = -50;
const PENALTY_FUZZY: i32 = -220;
const PENALTY_MISSING_G_INVALID_STEM: i32 = -120;
const PENALTY_MISSING_G_VALID_STEM: i32 = -260;
const PENALTY_TRANSPOSE: i32 = -550;
const PENALTY_TRANSPOSE_MISSING_G: i32 = -600;
const PENALTY_QWERTY: i32 = -750;
const PENALTY_DUPLICATE_COLLAPSE: i32 = -450;
const PENALTY_CROSS_BOUNDARY_SWAP: i32 = -550;

/// Compact everyday Chinese collocation priors used for Slot #3 next-word/next-char prediction
/// when no stronger user bigram exists.
const NEXT_WORD_PRIORS: &[(&str, &[&str])] = &[
    ("你好", &["吗", "呀", "世界"]),
    ("今天", &["天气", "晚上", "怎么"]),
    ("明天", &["见", "早上", "一起"]),
    ("显示", &["器", "屏", "出来"]),
    ("谢谢", &["你", "大家", "老板"]),
    ("我们", &["一起", "现在", "可以"]),
    ("什么", &["时候", "意思", "东西"]),
    ("没有", &["问题", "关系", "办法"]),
    ("已经", &["好了", "开始", "完成"]),
    ("可以", &["吗", "的", "直接"]),
    ("怎么", &["办", "样", "回事"]),
    ("现在", &["就", "开始", "怎么样"]),
    ("知道", &["了", "吗", "怎么"]),
    ("觉得", &["怎么样", "可以", "不错"]),
    ("喜欢", &["你", "这个", "玩"]),
    ("输入", &["法", "框", "内容"]),
    ("中文", &["输入法", "显示", "翻译"]),
    ("游戏", &["模式", "里", "画面"]),
    ("电脑", &["版", "上", "配置"]),
    ("工作", &["室", "时间", "顺利"]),
    ("时间", &["到了", "不够", "安排"]),
    ("问题", &["不大", "解决了", "是什么"]),
    ("开始", &["了", "吧", "工作"]),
    ("完成", &["了", "任务", "测试"]),
    ("感觉", &["不错", "怎么样", "很顺"]),
    ("大家", &["好", "一起", "注意"]),
    ("晚", &["安", "上", "点"]),
    ("早", &["安", "上", "点"]),
    ("在", &["吗", "哪", "家"]),
    ("打", &["游戏", "字", "一把"]),
    ("发", &["出去", "消息", "给你"]),
    ("看", &["一下", "看", "到了"]),
    ("去", &["哪", "玩", "看看"]),
    ("来", &["了", "吧", "看看"]),
    ("好", &["的", "啊", "吗"]),
    ("想", &["问一下", "要", "吃"]),
    ("等", &["一下", "会儿", "我"]),
    ("马上", &["来", "到", "好了"]),
    ("一起", &["玩", "走", "吃"]),
    ("真的", &["吗", "很", "不错"]),
    ("不过", &["我觉得", "还好", "确实"]),
    ("这个", &["问题", "版本", "效果"]),
    ("那个", &["地方", "意思", "时候"]),
    ("有点", &["卡", "慢", "帅"]),
    ("打开", &["看看", "设置", "游戏"]),
    ("关闭", &["了", "窗口", "后台"]),
    ("切换", &["输入法", "皮肤", "窗口"]),
    ("测试", &["一下", "通过", "结果"]),
    ("翻译", &["成英文", "一下", "功能"]),
    ("词库", &["同步", "更新", "大小"]),
    ("是", &["的", "不是", "什么"]),
    ("打字", &["习惯", "速度", "体验"]),
    ("习惯", &["了", "就好", "记录"]),
    ("输入法", &["切换", "设置", "皮肤"]),
    ("效果", &["不错", "怎么样", "更好"]),
    ("设置", &["一下", "里面", "面板"]),
    ("玻璃", &["效果", "质感", "罐"]),
    ("动画", &["效果", "流畅", "重播"]),
];

fn lookup_next_word_priors(word: &str) -> &'static [&'static str] {
    NEXT_WORD_PRIORS
        .iter()
        .find(|(k, _)| *k == word)
        .map(|(_, v)| *v)
        .unwrap_or(&[])
}

/// Configurable fuzzy-pinyin and missing-`g` options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FuzzyConfig {
    pub z_zh: bool,
    pub c_ch: bool,
    pub s_sh: bool,
    pub l_n: bool,
    pub in_ing: bool,
    pub en_eng: bool,
    pub an_ang: bool,
    pub missing_trailing_g: bool,
}

impl FuzzyConfig {
    /// Enables all fuzzy pinyin pairs and missing trailing `g` tolerance.
    pub fn all() -> Self {
        Self {
            z_zh: true,
            c_ch: true,
            s_sh: true,
            l_n: true,
            in_ing: true,
            en_eng: true,
            an_ang: true,
            missing_trailing_g: true,
        }
    }

    /// Disables all fuzzy pinyin pairs.
    pub fn none() -> Self {
        Self::default()
    }

    /// Builds a `FuzzyConfig` from `EngineConfig` flags.
    pub fn from_flags(fuzzy_pinyin: bool, enable_typo_correction: bool) -> Self {
        if fuzzy_pinyin {
            Self::all()
        } else {
            Self {
                missing_trailing_g: enable_typo_correction,
                ..Self::none()
            }
        }
    }
}

/// Decoder configuration combining scheme, fuzzy rules, typo tolerance, and candidate limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecoderConfig {
    pub scheme: PinyinScheme,
    pub fuzzy: FuzzyConfig,
    pub enable_typo_correction: bool,
    pub mixed_english: bool,
    pub chinese_punctuation: bool,
    pub special_font: crate::symbols_fonts::SpecialFontStyle,
    pub max_candidates: usize,
}

impl Default for DecoderConfig {
    fn default() -> Self {
        Self {
            scheme: PinyinScheme::FullPinyin,
            fuzzy: FuzzyConfig::from_flags(false, true),
            enable_typo_correction: true,
            mixed_english: true,
            chinese_punctuation: true,
            special_font: crate::symbols_fonts::SpecialFontStyle::Normal,
            max_candidates: 7,
        }
    }
}

/// A single decoded candidate produced by `LatticeDecoder`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedCandidate {
    pub text: String,
    pub matched_len: usize,
    pub syllables: String,
    pub compact_key: String,
    pub score: i32,
    pub comment: Option<String>,
    pub has_abbrev: bool,
    pub is_typo: bool,
}

/// Output of `LatticeDecoder::decode`, including ranked candidates and segmented preedit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeResult {
    pub candidates: Vec<DecodedCandidate>,
    pub formatted_preedit: String,
}

#[derive(Debug, Clone)]
struct SyllableToken {
    start: usize,
    end: usize,
    syllable: &'static str,
    is_abbrev: bool,
    penalty: i32,
    is_typo: bool,
}

#[derive(Debug, Clone)]
struct WordEdge {
    end: usize,
    word: String,
    syllables: String,
    compact_key: String,
    raw_spans: Vec<(usize, usize)>,
    edge_score: i32,
    has_abbrev: bool,
    is_typo: bool,
}

#[derive(Debug, Clone)]
struct BeamState {
    score: i32,
    text: String,
    syllables: Vec<String>,
    compact_key: String,
    raw_spans: Vec<(usize, usize)>,
    last_word: String,
    has_abbrev: bool,
    is_typo: bool,
}

#[inline]
fn candidate_tier(has_abbrev: bool, is_typo: bool) -> u8 {
    u8::from(has_abbrev || is_typo)
}

/// Stateless lattice decoder operating over a zero-copy `DictView` and optional `HabitStore`.
#[derive(Debug, Default)]
pub struct LatticeDecoder;

impl LatticeDecoder {
    /// Decodes `raw_input` using `dict`, optional `habits`, optional preceding context word,
    /// deterministic timestamp `now_secs`, and `config`.
    pub fn decode(
        dict: &DictView<'_>,
        habits: Option<&HabitStore>,
        prev_word: Option<&str>,
        raw_input: &str,
        now_secs: u64,
        config: &DecoderConfig,
    ) -> DecodeResult {
        let raw_trimmed = raw_input.trim();
        if raw_trimmed.is_empty() {
            return DecodeResult {
                candidates: Vec::new(),
                formatted_preedit: String::new(),
            };
        }
        if config.scheme.is_alt_scheme() {
            return crate::alt_schemes::decode_alt_scheme(
                raw_trimmed,
                config.scheme,
                config.max_candidates,
            );
        }
        let input = raw_trimmed.to_ascii_lowercase();

        let is_english_like =
            config.mixed_english && config.scheme == PinyinScheme::FullPinyin && looks_like_english(raw_trimmed);
        let has_explicit_upper_or_digit = config.scheme == PinyinScheme::FullPinyin
            && raw_trimmed
                .bytes()
                .any(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' || b == b'-');

        let mut merged: HashMap<(String, usize), DecodedCandidate> = HashMap::new();
        let mut best_full_score = i32::MIN;
        let mut has_exact_full = false;
        let mut best_preedit = if is_english_like {
            raw_trimmed.to_owned()
        } else {
            input.clone()
        };

        // Disable aggressive QWERTY pinyin rewriting when input looks like English
        // (e.g. `what`, `hello`, `GitHub`, `cs2`) so it never gets mangled into `wha't`.
        let effective_config = if is_english_like {
            DecoderConfig {
                enable_typo_correction: false,
                ..*config
            }
        } else {
            *config
        };

        // 1. Primary lattice pass on original input (skip if explicit uppercase/digit identifier).
        if !has_explicit_upper_or_digit {
            let primary = run_single_lattice(
                dict,
                habits,
                prev_word,
                &input,
                0,
                input.len(),
                effective_config.scheme.is_shuangpin(),
                now_secs,
                &effective_config,
            );
            if let Some(top) = primary.candidates.first() {
                if top.matched_len == input.len() {
                    best_full_score = top.score;
                    has_exact_full = !top.has_abbrev && !top.is_typo;
                    if !is_english_like {
                        best_preedit = primary.formatted_preedit;
                    }
                }
            }
            merge_candidates(&mut merged, primary.candidates);
        }

        // 2. FullPinyin whole-string typo normalization passes (duplicate collapse + cross-boundary swap).
        if !is_english_like
            && effective_config.scheme == PinyinScheme::FullPinyin
            && effective_config.enable_typo_correction
        {
            // 2a. Repeated letter collapse (e.g. `nihhaoo` -> `nihao`).
            if let Some(collapsed) = collapse_repeated_ascii(&input) {
                if collapsed != input {
                    let res = run_single_lattice(
                        dict,
                        habits,
                        prev_word,
                        &collapsed,
                        PENALTY_DUPLICATE_COLLAPSE,
                        input.len(),
                        true,
                        now_secs,
                        &effective_config,
                    );
                    if let Some(top) = res.candidates.first() {
                        if !has_exact_full && top.matched_len == input.len() && top.score > best_full_score {
                            best_full_score = top.score;
                            best_preedit = res.formatted_preedit;
                        }
                    }
                    merge_candidates(&mut merged, res.candidates);
                }
            }

            // 2b. Single adjacent transposition across the full string (handles cross-boundary swaps like `nhiao` -> `nihao`).
            // Skipped when exact full match already succeeded or on long sentences (>10 chars) to prevent typing lag.
            let bytes = input.as_bytes();
            if !has_exact_full && bytes.len() >= 2 && bytes.len() <= 10 {
                for i in 0..bytes.len() - 1 {
                    if bytes[i] == bytes[i + 1] {
                        continue;
                    }
                    let mut swapped = bytes.to_vec();
                    swapped.swap(i, i + 1);
                    if let Ok(swapped_str) = std::str::from_utf8(&swapped) {
                        // Fast pre-check: only run full lattice if swapped string starts a valid syllable or dictionary key.
                        if starts_with_plausible_syllable(swapped_str) {
                            let res = run_single_lattice(
                                dict,
                                habits,
                                prev_word,
                                swapped_str,
                                PENALTY_CROSS_BOUNDARY_SWAP,
                                input.len(),
                                true,
                                now_secs,
                                &effective_config,
                            );
                            if let Some(top) = res.candidates.first() {
                                if top.matched_len == input.len() && top.score > best_full_score {
                                    best_full_score = top.score;
                                    best_preedit = res.formatted_preedit;
                                }
                            }
                            merge_candidates(&mut merged, res.candidates);
                        }
                    }
                }
            }
        }

        let mut candidates: Vec<DecodedCandidate> = merged.into_values().collect();
        candidates.sort_by(|a, b| {
            let a_full = a.matched_len == input.len();
            let b_full = b.matched_len == input.len();
            let a_tier = candidate_tier(a.has_abbrev, a.is_typo);
            let b_tier = candidate_tier(b.has_abbrev, b.is_typo);
            b_full
                .cmp(&a_full)
                .then_with(|| a_tier.cmp(&b_tier))
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| b.matched_len.cmp(&a.matched_len))
                .then_with(|| a.text.cmp(&b.text))
        });

        // 3. Mixed Chinese-English candidate fusion (disabled in Shuangpin schemes where raw keys are coded pairs).
        if config.mixed_english && config.scheme == PinyinScheme::FullPinyin {
            let mut english_items: Vec<DecodedCandidate> = Vec::new();
            let has_chinese_full = candidates.iter().any(|c| c.matched_len == input.len());

            if has_explicit_upper_or_digit {
                let exact_display = lookup_english_exact(&input)
                    .filter(|_| !raw_trimmed.bytes().any(|b| b.is_ascii_uppercase()))
                    .unwrap_or(raw_trimmed);
                english_items.push(DecodedCandidate {
                    text: exact_display.to_owned(),
                    matched_len: raw_trimmed.len(),
                    syllables: String::new(),
                    compact_key: input.clone(),
                    score: 10_000,
                    comment: Some("EN".to_owned()),
                    has_abbrev: false,
                    is_typo: false,
                });
            }

            if let Some(h) = habits {
                // Always surface user-learned English/mixed completions when input >= 2 ASCII chars,
                // so a single commit of e.g. `antigravity` recalls immediately on `antigr`.
                if input.len() >= 2 && input.is_ascii() {
                    for (idx, (word, habit_score)) in
                        h.lookup_english_prefix(&input, now_secs, 5).into_iter().enumerate()
                    {
                        if english_items.iter().any(|e| e.text.eq_ignore_ascii_case(&word)) {
                            continue;
                        }
                        let exact = word.eq_ignore_ascii_case(&input);
                        let base = if exact {
                            5_200
                        } else if is_english_like || !has_chinese_full {
                            4_200 - (idx as i32 * 40)
                        } else {
                            1_800 - (idx as i32 * 40)
                        };
                        english_items.push(DecodedCandidate {
                            text: word,
                            matched_len: raw_trimmed.len(),
                            syllables: String::new(),
                            compact_key: input.clone(),
                            score: base + habit_score,
                            comment: Some("EN".to_owned()),
                            has_abbrev: false,
                            is_typo: false,
                        });
                    }
                }
            }

            if is_english_like || !has_chinese_full || lookup_english_exact(&input).is_some() {
                for (idx, word) in lookup_english_prefix(&input, 4).into_iter().enumerate() {
                    let display = if has_explicit_upper_or_digit && word.eq_ignore_ascii_case(raw_trimmed) {
                        raw_trimmed.to_owned()
                    } else {
                        word.to_owned()
                    };
                    if english_items.iter().any(|e| e.text.eq_ignore_ascii_case(&display)) {
                        continue;
                    }
                    let exact = word.eq_ignore_ascii_case(&input);
                    let habit_boost = habits
                        .map(|h| h.english_boost(&input, &display, now_secs))
                        .unwrap_or(0);
                    let base = if is_english_like && exact {
                        5_000
                    } else if is_english_like {
                        3_500 - (idx as i32 * 40)
                    } else if exact && !has_chinese_full {
                        2_000
                    } else {
                        // Coexist nicely with valid Chinese pinyin (e.g. `he`, `can`, `me`).
                        -900 - (idx as i32 * 30)
                    };
                    english_items.push(DecodedCandidate {
                        text: display,
                        matched_len: raw_trimmed.len(),
                        syllables: String::new(),
                        compact_key: input.clone(),
                        score: base + habit_boost,
                        comment: Some("EN".to_owned()),
                        has_abbrev: false,
                        is_typo: false,
                    });
                }
            }

            // Ensure raw ASCII input is always selectable for English-like input or fallback.
            if is_english_like || has_explicit_upper_or_digit {
                let raw_str = raw_trimmed.to_owned();
                if !english_items.iter().any(|e| e.text.eq_ignore_ascii_case(&raw_str)) {
                    let habit_boost = habits
                        .map(|h| h.english_boost(&input, &raw_str, now_secs))
                        .unwrap_or(0);
                    english_items.push(DecodedCandidate {
                        text: raw_str,
                        matched_len: raw_trimmed.len(),
                        syllables: String::new(),
                        compact_key: input.clone(),
                        score: 3_000 + habit_boost,
                        comment: Some("EN".to_owned()),
                        has_abbrev: false,
                        is_typo: false,
                    });
                }
            }

            // Keep English completions ordered highest-score-first so exact/prefix matches beat raw fallback.
            english_items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.text.cmp(&b.text)));

            if is_english_like || has_explicit_upper_or_digit {
                let has_exact_english = !english_items.is_empty()
                    && english_items.iter().any(|e| {
                        let el = e.text.to_ascii_lowercase();
                        (lookup_english_exact(&el).is_some() && (el == input || (input.len() >= 3 && el.starts_with(&input))))
                            || has_explicit_upper_or_digit
                            || (input.len() >= 2
                                && habits.is_some_and(|h| {
                                    !h.lookup_english_prefix(&input, now_secs, 1).is_empty()
                                }))
                    });
                if has_exact_english || !has_chinese_full {
                    let mut combined = english_items;
                    for c in candidates {
                        if !combined.iter().any(|e| e.text == c.text) {
                            combined.push(c);
                        }
                    }
                    candidates = combined;
                    best_preedit = raw_trimmed.to_owned();
                } else {
                    // Initialism with no English word match (e.g. `yxlm` -> `英雄联盟`):
                    // keep Chinese initialism #1 and place raw English cleanly behind.
                    for item in english_items {
                        if !candidates.iter().any(|c| c.text == item.text) {
                            candidates.push(item);
                        }
                    }
                }
            } else {
                // Append English option cleanly inside the visible page if not already present.
                let mut learned_prefix_slot = 1usize;
                for item in english_items {
                    if !candidates.iter().any(|c| c.text == item.text) {
                        if item.score >= 1_800 && candidates.len() >= learned_prefix_slot {
                            candidates.insert(learned_prefix_slot, item);
                            learned_prefix_slot = (learned_prefix_slot + 1).min(4);
                        } else {
                            candidates.push(item);
                        }
                    }
                }
                // Always keep raw English token reachable on page 1 if not already in top 6.
                let raw_str = raw_trimmed.to_owned();
                if input.len() >= 2
                    && !candidates.iter().take(6).any(|c| c.text == raw_str)
                {
                    let raw_cand = DecodedCandidate {
                        text: raw_str,
                        matched_len: raw_trimmed.len(),
                        syllables: String::new(),
                        compact_key: input.clone(),
                        score: -950,
                        comment: None,
                        has_abbrev: false,
                        is_typo: false,
                    };
                    let insert_at = candidates.len().min(5);
                    candidates.insert(insert_at, raw_cand);
                }
            }
        }

        // 4. Pin next-word / next-char recommendation strictly to Candidate Slot #3 (index 2)
        //    for CJK-primary queries while leaving slots #1 and #2 untouched.
        if candidates.len() >= 2
            && candidates[0].matched_len == input.len()
            && candidates[0].comment.as_deref() != Some("EN")
            && !is_english_like
        {
            apply_slot_three_recommendation(
                dict,
                &mut candidates,
                habits,
                prev_word,
                now_secs,
                input.len(),
            );
        }

        let limit = config.max_candidates.max(1).max(168);
        candidates.truncate(limit);

        if config.special_font != crate::symbols_fonts::SpecialFontStyle::Normal {
            let style = config.special_font;
            let mut transformed = Vec::with_capacity(candidates.len());
            for (idx, mut c) in candidates.into_iter().enumerate() {
                if style == crate::symbols_fonts::SpecialFontStyle::OrnamentLuna {
                    if idx < 5 && !c.text.is_empty() {
                        c.text = crate::symbols_fonts::transform_special_font(&c.text, style);
                    }
                } else if c.text.is_ascii() {
                    c.text = crate::symbols_fonts::transform_special_font(&c.text, style);
                }
                transformed.push(c);
            }
            candidates = transformed;
        }

        DecodeResult {
            candidates,
            formatted_preedit: best_preedit,
        }
    }
}

fn apply_slot_three_recommendation(
    dict: &DictView<'_>,
    candidates: &mut Vec<DecodedCandidate>,
    habits: Option<&HabitStore>,
    prev_word: Option<&str>,
    now_secs: u64,
    input_len: usize,
) {
    let top_text = candidates[0].text.clone();
    let top_matched_len = candidates[0].matched_len;
    let top_syllables = candidates[0].syllables.clone();
    let top_compact_key = candidates[0].compact_key.clone();

    let insert_rec = |candidates: &mut Vec<DecodedCandidate>,
                      rec_text: String,
                      syllables: String,
                      compact_key: String| {
        if candidates.iter().take(2).any(|c| c.text == rec_text) {
            return false;
        }
        if habits.is_some_and(|h| h.is_suppressed(&compact_key, &rec_text)) {
            return false;
        }
        if let Some(dup_idx) = candidates[2..].iter().position(|c| c.text == rec_text) {
            candidates.remove(2 + dup_idx);
        }
        candidates.insert(
            2,
            DecodedCandidate {
                text: rec_text,
                matched_len: top_matched_len,
                syllables,
                compact_key,
                score: candidates[1].score.saturating_sub(1),
                comment: Some("荐".to_owned()),
                has_abbrev: false,
                is_typo: false,
            },
        );
        true
    };

    // Priority 1: context match from `prev_word` promoting an existing matching candidate in [2..].
    if let Some(prev) = prev_word.map(str::trim).filter(|s| !s.is_empty()) {
        let mut predicted: Vec<String> = habits
            .map(|h| {
                h.predict_next_words(prev, now_secs, 4)
                    .into_iter()
                    .map(|(w, _)| w)
                    .collect()
            })
            .unwrap_or_default();
        for prior in lookup_next_word_priors(prev) {
            if !predicted.iter().any(|w| w == prior) {
                predicted.push((*prior).to_owned());
            }
        }
        for target in &predicted {
            if candidates.iter().take(2).any(|c| &c.text == target) {
                return;
            }
            if let Some(pos) = candidates[2..]
                .iter()
                .position(|c| &c.text == target && c.matched_len == input_len)
            {
                let mut promoted = candidates.remove(2 + pos);
                promoted.comment = Some("荐".to_owned());
                candidates.insert(2, promoted);
                return;
            }
        }
    }

    // Priority 2 & 3: user habit bigram suffix or curated everyday prior extending `candidates[0]`.
    let mut suffixes: Vec<String> = habits
        .map(|h| {
            h.predict_next_words(&top_text, now_secs, 3)
                .into_iter()
                .map(|(w, _)| w)
                .collect()
        })
        .unwrap_or_default();
    for prior in lookup_next_word_priors(&top_text) {
        if !suffixes.iter().any(|w| w == prior) {
            suffixes.push((*prior).to_owned());
        }
    }
    for suf in suffixes {
        let rec_text = format!("{top_text}{suf}");
        if insert_rec(
            candidates,
            rec_text,
            top_syllables.clone(),
            top_compact_key.clone(),
        ) {
            return;
        }
    }

    // Priority 4: `.ddict` O(log K) prefix associative lookup extending `candidates[0]`.
    if !top_compact_key.is_empty() {
        let top_char_len = top_text.chars().count();
        let mut best_entry: Option<(String, String, String, i32)> = None;
        for (_, entry) in dict.lookup_prefix(&top_compact_key, 24) {
            if !entry.word.starts_with(&top_text) || entry.word.len() <= top_text.len() {
                continue;
            }
            let cand_char_len = entry.word.chars().count();
            if cand_char_len > top_char_len + 3 {
                continue;
            }
            let entry_compact: String = entry.syllables.split_whitespace().collect();
            if habits.is_some_and(|h| h.is_suppressed(&entry_compact, entry.word)) {
                continue;
            }
            if candidates.iter().take(2).any(|c| c.text == entry.word) {
                continue;
            }
            let replace = match best_entry {
                Some((_, _, _, best_freq)) => entry.freq > best_freq,
                None => true,
            };
            if replace {
                best_entry = Some((
                    entry.word.to_owned(),
                    entry.syllables.to_owned(),
                    entry_compact,
                    entry.freq,
                ));
            }
        }
        if let Some((rec_word, rec_syls, rec_compact, _)) = best_entry {
            let _ = insert_rec(candidates, rec_word, rec_syls, rec_compact);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_single_lattice(
    dict: &DictView<'_>,
    habits: Option<&HabitStore>,
    prev_word: Option<&str>,
    input: &str,
    global_penalty: i32,
    mapped_full_len: usize,
    use_canonical_preedit: bool,
    now_secs: u64,
    config: &DecoderConfig,
) -> DecodeResult {
    let n = input.len();
    let tokens_by_pos = build_syllable_lattice(input, config);
    let edges_by_pos = build_word_lattice(dict, habits, &tokens_by_pos, n, now_secs);

    // Beam search Viterbi over nodes 0..=n.
    let mut beams: Vec<Vec<BeamState>> = vec![Vec::new(); n + 1];
    beams[0].push(BeamState {
        score: global_penalty,
        text: String::new(),
        syllables: Vec::new(),
        compact_key: String::new(),
        raw_spans: Vec::new(),
        last_word: prev_word.unwrap_or("").to_owned(),
        has_abbrev: false,
        is_typo: global_penalty != 0,
    });

    for pos in 0..n {
        if beams[pos].is_empty() || edges_by_pos[pos].is_empty() {
            continue;
        }
        let current_beam = beams[pos].clone();
        for state in &current_beam {
            for edge in &edges_by_pos[pos] {
                let bigram = habits
                    .filter(|_| !state.last_word.is_empty())
                    .map(|h| h.bigram_boost(&state.last_word, &edge.word, now_secs))
                    .unwrap_or(0);
                let next_score = state.score + edge.edge_score + bigram;
                let mut next_text = state.text.clone();
                next_text.push_str(&edge.word);
                let mut next_syls = state.syllables.clone();
                for s in edge.syllables.split_whitespace() {
                    next_syls.push(s.to_owned());
                }
                let mut next_compact = state.compact_key.clone();
                next_compact.push_str(&edge.compact_key);
                let mut next_spans = state.raw_spans.clone();
                next_spans.extend_from_slice(&edge.raw_spans);

                beams[edge.end].push(BeamState {
                    score: next_score,
                    text: next_text,
                    syllables: next_syls,
                    compact_key: next_compact,
                    raw_spans: next_spans,
                    last_word: edge.word.clone(),
                    has_abbrev: state.has_abbrev || edge.has_abbrev,
                    is_typo: state.is_typo || edge.is_typo,
                });
            }
        }

        // Prune each touched target beam once after expanding all states at `pos`.
        let mut touched = vec![false; n + 1];
        for edge in &edges_by_pos[pos] {
            touched[edge.end] = true;
        }
        for (end_idx, is_touched) in touched.into_iter().enumerate() {
            if is_touched {
                prune_beam(&mut beams[end_idx], BEAM_WIDTH);
            }
        }
    }

    let mut candidates: Vec<DecodedCandidate> = Vec::new();
    let mut formatted_preedit = input.to_owned();

    // 1. Collect full-span decoded sentences/words from beams[n], filtering out suppressed phrases
    //    even if they were re-synthesized by concatenating single-character edges.
    prune_beam(&mut beams[n], BEAM_WIDTH * 2);
    beams[n].retain(|st| !habits.is_some_and(|h| h.is_suppressed(&st.compact_key, &st.text)));

    if let Some(best) = beams[n].first() {
        formatted_preedit = if use_canonical_preedit {
            best.syllables.join("'")
        } else {
            format_raw_spans(input, &best.raw_spans, &best.syllables)
        };
    }

    for st in &beams[n] {
        candidates.push(DecodedCandidate {
            text: st.text.clone(),
            matched_len: mapped_full_len,
            syllables: st.syllables.join(" "),
            compact_key: st.compact_key.clone(),
            score: st.score,
            comment: None,
            has_abbrev: st.has_abbrev,
            is_typo: st.is_typo,
        });
    }

    // 1b. Direct full-key / initial / single-syllable Shuangpin lookup bypasses
    //     MAX_ENTRIES_PER_EDGE=8 and BEAM_WIDTH=16 so single letters (`y`, `zh`),
    //     single syllables (`shi`, `lv`, `you`), and Shuangpin pairs (`ui` -> `shi`)
    //     expose full multi-page character lists cleanly.
    if global_penalty == 0 && mapped_full_len == n {
        let prev = prev_word.unwrap_or("");
        if config.scheme.is_shuangpin() {
            if n == 2 {
                let b = input.as_bytes();
                for syl in decode_shuangpin_pair(config.scheme, b[0] as char, b[1] as char) {
                    dict.visit_exact(syl, 256, |entry| {
                        if entry.syllables.contains(' ') {
                            return;
                        }
                        let compact: String = entry.syllables.split_whitespace().collect();
                        if habits.is_some_and(|h| h.is_suppressed(&compact, entry.word)) {
                            return;
                        }
                        let freq_unit = normalize_freq_score(entry.freq);
                        let habit_boost = habits
                            .map(|h| h.unigram_boost(&compact, entry.word, now_secs))
                            .unwrap_or(0);
                        let bigram = habits
                            .filter(|_| !prev.is_empty())
                            .map(|h| h.bigram_boost(prev, entry.word, now_secs))
                            .unwrap_or(0);
                        let score = freq_unit - WORD_BOUNDARY_COST + 200 + habit_boost + bigram;
                        candidates.push(DecodedCandidate {
                            text: entry.word.to_owned(),
                            matched_len: n,
                            syllables: entry.syllables.to_owned(),
                            compact_key: compact,
                            score,
                            comment: None,
                            has_abbrev: false,
                            is_typo: false,
                        });
                    });
                    if let Some(valid) = lookup_valid_syllable(syl) {
                        for fuzzy_syl in expand_fuzzy_syllable(valid, config.fuzzy) {
                            dict.visit_exact(fuzzy_syl, 32, |entry| {
                                if entry.syllables.contains(' ') {
                                    return;
                                }
                                let compact: String = entry.syllables.split_whitespace().collect();
                                if habits.is_some_and(|h| h.is_suppressed(&compact, entry.word)) {
                                    return;
                                }
                                let freq_unit = normalize_freq_score(entry.freq);
                                let habit_boost = habits
                                    .map(|h| h.unigram_boost(&compact, entry.word, now_secs))
                                    .unwrap_or(0);
                                let bigram = habits
                                    .filter(|_| !prev.is_empty())
                                    .map(|h| h.bigram_boost(prev, entry.word, now_secs))
                                    .unwrap_or(0);
                                let score = freq_unit
                                    - WORD_BOUNDARY_COST
                                    + PENALTY_FUZZY
                                    + habit_boost
                                    + bigram;
                                candidates.push(DecodedCandidate {
                                    text: entry.word.to_owned(),
                                    matched_len: n,
                                    syllables: entry.syllables.to_owned(),
                                    compact_key: compact,
                                    score,
                                    comment: None,
                                    has_abbrev: false,
                                    is_typo: true,
                                });
                            });
                        }
                    }
                }
            }
        } else {
            let is_single_syl = is_valid_syllable(input);
            let is_single_initial = (n == 1 && input.as_bytes()[0].is_ascii_lowercase())
                || matches!(input, "zh" | "ch" | "sh");
            let direct_cap = if is_single_syl { 256 } else { 48 };
            dict.visit_exact(input, direct_cap, |entry| {
                let compact: String = entry.syllables.split_whitespace().collect();
                if habits.is_some_and(|h| h.is_suppressed(&compact, entry.word)) {
                    return;
                }
                let is_multi_syl_collision = is_single_syl && entry.syllables.contains(' ');
                let freq_unit = normalize_freq_score(entry.freq);
                let habit_boost = habits
                    .map(|h| h.unigram_boost(&compact, entry.word, now_secs))
                    .unwrap_or(0);
                let bigram = habits
                    .filter(|_| !prev.is_empty())
                    .map(|h| h.bigram_boost(prev, entry.word, now_secs))
                    .unwrap_or(0);
                let collision_adj = if is_single_syl && !is_multi_syl_collision {
                    200
                } else {
                    0
                };
                let score = freq_unit - WORD_BOUNDARY_COST + collision_adj + habit_boost + bigram;
                candidates.push(DecodedCandidate {
                    text: entry.word.to_owned(),
                    matched_len: n,
                    syllables: entry.syllables.to_owned(),
                    compact_key: compact,
                    score,
                    comment: None,
                    has_abbrev: false,
                    is_typo: is_multi_syl_collision,
                });
            });

            // Direct initial expansion for single-letter consonants (`b..z`) and digraphs (`zh/ch/sh`).
            if is_single_initial {
                let init_key = if matches!(input, "zh" | "ch" | "sh") {
                    &input[..1]
                } else {
                    input
                };
                let want_digraph = matches!(input, "zh" | "ch" | "sh");
                let scan_cap = if want_digraph { 2048 } else { 512 };
                let mut accepted = 0usize;
                dict.visit_initials(init_key, scan_cap, |entry| {
                    if want_digraph && !entry.syllables.starts_with(input) {
                        return true;
                    }
                    if entry.word.chars().count() != 1 {
                        return true;
                    }
                    let compact: String = entry.syllables.split_whitespace().collect();
                    if habits.is_some_and(|h| h.is_suppressed(&compact, entry.word)) {
                        return true;
                    }
                    let freq_unit = normalize_freq_score(entry.freq);
                    let habit_boost = habits
                        .map(|h| h.unigram_boost(&compact, entry.word, now_secs))
                        .unwrap_or(0);
                    let bigram = habits
                        .filter(|_| !prev.is_empty())
                        .map(|h| h.bigram_boost(prev, entry.word, now_secs))
                        .unwrap_or(0);
                    let score = freq_unit - WORD_BOUNDARY_COST + habit_boost + bigram;
                    candidates.push(DecodedCandidate {
                        text: entry.word.to_owned(),
                        matched_len: n,
                        syllables: entry.syllables.to_owned(),
                        compact_key: compact,
                        score,
                        comment: None,
                        has_abbrev: false,
                        is_typo: false,
                    });
                    accepted += 1;
                    accepted < 168
                });
            }

            // Fuzzy single-syllable matches go into Tier 1 (strictly below exact matches).
            if is_single_syl {
                if let Some(valid) = lookup_valid_syllable(input) {
                    for fuzzy_syl in expand_fuzzy_syllable(valid, config.fuzzy) {
                        dict.visit_exact(fuzzy_syl, 32, |entry| {
                            if entry.syllables.contains(' ') {
                                return;
                            }
                            let compact: String = entry.syllables.split_whitespace().collect();
                            if habits.is_some_and(|h| h.is_suppressed(&compact, entry.word)) {
                                return;
                            }
                            let freq_unit = normalize_freq_score(entry.freq);
                            let habit_boost = habits
                                .map(|h| h.unigram_boost(&compact, entry.word, now_secs))
                                .unwrap_or(0);
                            let bigram = habits
                                .filter(|_| !prev.is_empty())
                                .map(|h| h.bigram_boost(prev, entry.word, now_secs))
                                .unwrap_or(0);
                            let score = freq_unit
                                - WORD_BOUNDARY_COST
                                + PENALTY_FUZZY
                                + habit_boost
                                + bigram;
                            candidates.push(DecodedCandidate {
                                text: entry.word.to_owned(),
                                matched_len: n,
                                syllables: entry.syllables.to_owned(),
                                compact_key: compact,
                                score,
                                comment: None,
                                has_abbrev: false,
                                is_typo: true,
                            });
                        });
                    }
                }
            }
        }
    }

    // 2. Include partial prefix words (matched_len < n) only on primary un-transformed pass
    //    to support incremental prefix selection (e.g. picking first word of a long phrase).
    if global_penalty == 0 && mapped_full_len == n {
        let mut prefix_edges: Vec<&WordEdge> = edges_by_pos[0]
            .iter()
            .filter(|e| e.end < n)
            .collect();
        prefix_edges.sort_by(|a, b| {
            b.end
                .cmp(&a.end)
                .then_with(|| b.edge_score.cmp(&a.edge_score))
        });
        for edge in prefix_edges.into_iter().take(12) {
            candidates.push(DecodedCandidate {
                text: edge.word.clone(),
                matched_len: edge.end,
                syllables: edge.syllables.clone(),
                compact_key: edge.compact_key.clone(),
                score: edge.edge_score,
                comment: None,
                has_abbrev: edge.has_abbrev,
                is_typo: edge.is_typo,
            });
        }

        // 2b. Enrich first-syllable partial-prefix characters (e.g. `xianshi` -> `先/现/显/线/...`).
        if !config.scheme.is_shuangpin() && n > 1 {
            let max_prefix = 6.min(n - 1);
            if let Some(first_len) = (1..=max_prefix).rev().find(|&l| is_valid_syllable(&input[..l])) {
                let first_syl = &input[..first_len];
                dict.visit_exact(first_syl, 32, |entry| {
                    let compact: String = entry.syllables.split_whitespace().collect();
                    if habits.is_some_and(|h| h.is_suppressed(&compact, entry.word)) {
                        return;
                    }
                    let freq_unit = normalize_freq_score(entry.freq);
                    let habit_boost = habits
                        .map(|h| h.unigram_boost(&compact, entry.word, now_secs))
                        .unwrap_or(0);
                    let score = freq_unit - WORD_BOUNDARY_COST + habit_boost;
                    candidates.push(DecodedCandidate {
                        text: entry.word.to_owned(),
                        matched_len: first_len,
                        syllables: entry.syllables.to_owned(),
                        compact_key: compact,
                        score,
                        comment: None,
                        has_abbrev: false,
                        is_typo: false,
                    });
                });
            }
        }

        // 3. Prefix completion fallback if nothing reached `n` (e.g. user is mid-syllable like `zhon` without missing-g or `shur`).
        if beams[n].is_empty() && !config.scheme.is_shuangpin() {
            for (_, entry) in dict.lookup_prefix(input, 48) {
                let compact: String = entry.syllables.split_whitespace().collect();
                if habits.is_some_and(|h| h.is_suppressed(&compact, entry.word)) {
                    continue;
                }
                let habit_boost = habits
                    .map(|h| h.unigram_boost(&compact, entry.word, now_secs))
                    .unwrap_or(0);
                candidates.push(DecodedCandidate {
                    text: entry.word.to_owned(),
                    matched_len: mapped_full_len,
                    syllables: entry.syllables.to_owned(),
                    compact_key: compact,
                    score: (entry.freq / 2) + habit_boost - 300,
                    comment: None,
                    has_abbrev: false,
                    is_typo: false,
                });
            }
        }
    }

    DecodeResult {
        candidates,
        formatted_preedit,
    }
}

fn build_syllable_lattice(input: &str, config: &DecoderConfig) -> Vec<Vec<SyllableToken>> {
    let n = input.len();
    let mut by_pos: Vec<Vec<SyllableToken>> = vec![Vec::new(); n];

    if config.scheme.is_shuangpin() {
        let bytes = input.as_bytes();
        let mut pos = 0;
        while pos < n {
            if pos + 2 <= n {
                let c1 = bytes[pos] as char;
                let c2 = bytes[pos + 1] as char;
                let decoded = decode_shuangpin_pair(config.scheme, c1, c2);
                for syl in decoded {
                    insert_best_token(
                        &mut by_pos[pos],
                        SyllableToken {
                            start: pos,
                            end: pos + 2,
                            syllable: syl,
                            is_abbrev: false,
                            penalty: 0,
                            is_typo: false,
                        },
                    );
                    for fuzzy_syl in expand_fuzzy_syllable(syl, config.fuzzy) {
                        insert_best_token(
                            &mut by_pos[pos],
                            SyllableToken {
                                start: pos,
                                end: pos + 2,
                                syllable: fuzzy_syl,
                                is_abbrev: false,
                                penalty: PENALTY_FUZZY,
                                is_typo: false,
                            },
                        );
                    }
                }
                pos += 2;
            } else {
                let c1 = bytes[pos] as char;
                for &init in shuangpin_initial_candidates(config.scheme, c1) {
                    insert_best_token(
                        &mut by_pos[pos],
                        SyllableToken {
                            start: pos,
                            end: pos + 1,
                            syllable: init,
                            is_abbrev: true,
                            penalty: PENALTY_SINGLE_ABBREV,
                            is_typo: false,
                        },
                    );
                }
                pos += 1;
            }
        }
        return by_pos;
    }

    // FullPinyin unified lattice: exact syllables + initials + fuzzy + missing-g + transposition + QWERTY.
    let bytes = input.as_bytes();
    for pos in 0..n {
        let max_len = (n - pos).min(6);

        // 1. Exact valid syllables & fuzzy/missing-g expansions.
        for len in 1..=max_len {
            let slice = &input[pos..pos + len];
            if let Some(valid) = lookup_valid_syllable(slice) {
                insert_best_token(
                    &mut by_pos[pos],
                    SyllableToken {
                        start: pos,
                        end: pos + len,
                        syllable: valid,
                        is_abbrev: false,
                        penalty: 0,
                        is_typo: false,
                    },
                );

                // Configurable fuzzy variants.
                for fuzzy_syl in expand_fuzzy_syllable(valid, config.fuzzy) {
                    insert_best_token(
                        &mut by_pos[pos],
                        SyllableToken {
                            start: pos,
                            end: pos + len,
                            syllable: fuzzy_syl,
                            is_abbrev: false,
                            penalty: PENALTY_FUZZY,
                            is_typo: false,
                        },
                    );
                }

                // Missing trailing 'g' on a valid -n stem (e.g. `wan` -> `wang`, `jin` -> `jing`).
                if config.fuzzy.missing_trailing_g && valid.ends_with('n') {
                    let mut with_g = String::with_capacity(valid.len() + 1);
                    with_g.push_str(valid);
                    with_g.push('g');
                    if let Some(g_syl) = lookup_valid_syllable(&with_g) {
                        insert_best_token(
                            &mut by_pos[pos],
                            SyllableToken {
                                start: pos,
                                end: pos + len,
                                syllable: g_syl,
                                is_abbrev: false,
                                penalty: PENALTY_MISSING_G_VALID_STEM,
                                is_typo: false,
                            },
                        );
                    }
                }
            } else if config.fuzzy.missing_trailing_g && len >= 3 && slice.ends_with('n') {
                // Missing trailing 'g' on an invalid stem like `zhon` -> `zhong`, `gon` -> `gong`.
                let mut with_g = String::with_capacity(len + 1);
                with_g.push_str(slice);
                with_g.push('g');
                if let Some(g_syl) = lookup_valid_syllable(&with_g) {
                    insert_best_token(
                        &mut by_pos[pos],
                        SyllableToken {
                            start: pos,
                            end: pos + len,
                            syllable: g_syl,
                            is_abbrev: false,
                            penalty: PENALTY_MISSING_G_INVALID_STEM,
                            is_typo: false,
                        },
                    );
                }
            }
        }

        // 2. Initial / abbreviated edges (unified in the same lattice for mixed & initialism decoding).
        if let Some(init_1) = valid_single_initial(bytes[pos]) {
            insert_best_token(
                &mut by_pos[pos],
                SyllableToken {
                    start: pos,
                    end: pos + 1,
                    syllable: init_1,
                    is_abbrev: true,
                    penalty: PENALTY_SINGLE_ABBREV,
                    is_typo: false,
                },
            );
            if config.fuzzy.l_n {
                if init_1 == "l" {
                    insert_best_token(
                        &mut by_pos[pos],
                        SyllableToken {
                            start: pos,
                            end: pos + 1,
                            syllable: "n",
                            is_abbrev: true,
                            penalty: PENALTY_SINGLE_ABBREV + PENALTY_FUZZY,
                            is_typo: false,
                        },
                    );
                } else if init_1 == "n" {
                    insert_best_token(
                        &mut by_pos[pos],
                        SyllableToken {
                            start: pos,
                            end: pos + 1,
                            syllable: "l",
                            is_abbrev: true,
                            penalty: PENALTY_SINGLE_ABBREV + PENALTY_FUZZY,
                            is_typo: false,
                        },
                    );
                }
            }
        }
        if pos + 2 <= n {
            if let Some(init_2) = valid_digraph_initial(&input[pos..pos + 2]) {
                insert_best_token(
                    &mut by_pos[pos],
                    SyllableToken {
                        start: pos,
                        end: pos + 2,
                        syllable: init_2,
                        is_abbrev: true,
                        penalty: PENALTY_DIGRAPH_ABBREV,
                        is_typo: false,
                    },
                );
                // Fuzzy digraph <-> flat initial (`zh` -> `z`, `ch` -> `c`, `sh` -> `s`).
                if (init_2 == "zh" && config.fuzzy.z_zh)
                    || (init_2 == "ch" && config.fuzzy.c_ch)
                    || (init_2 == "sh" && config.fuzzy.s_sh)
                {
                    let flat = match init_2 {
                        "zh" => "z",
                        "ch" => "c",
                        _ => "s",
                    };
                    insert_best_token(
                        &mut by_pos[pos],
                        SyllableToken {
                            start: pos,
                            end: pos + 2,
                            syllable: flat,
                            is_abbrev: true,
                            penalty: PENALTY_DIGRAPH_ABBREV + PENALTY_FUZZY,
                            is_typo: false,
                        },
                    );
                }
            }
        }

        // 3. In-syllable typo correction edges (adjacent transposition & QWERTY neighbor substitution).
        // On long sentences (>10 chars), only probe typo variants at positions without an exact len>=2 syllable.
        let has_exact_multi = by_pos[pos]
            .iter()
            .any(|t| !t.is_abbrev && !t.is_typo && (t.end - t.start) >= 2);
        if config.enable_typo_correction && (n <= 10 || !has_exact_multi) {
            for len in 2..=max_len {
                let slice = &input[pos..pos + len];
                let sb = slice.as_bytes();

                // 3a. Adjacent transposition inside syllable (e.g. `hoa` -> `hao`, `gno` -> `gon` -> `gong`).
                for k in 0..len - 1 {
                    if sb[k] == sb[k + 1] {
                        continue;
                    }
                    let mut buf = sb.to_vec();
                    buf.swap(k, k + 1);
                    if let Ok(swapped) = std::str::from_utf8(&buf) {
                        if let Some(valid) = lookup_valid_syllable(swapped) {
                            insert_best_token(
                                &mut by_pos[pos],
                                SyllableToken {
                                    start: pos,
                                    end: pos + len,
                                    syllable: valid,
                                    is_abbrev: false,
                                    penalty: PENALTY_TRANSPOSE,
                                    is_typo: true,
                                },
                            );
                        } else if config.fuzzy.missing_trailing_g && swapped.ends_with('n') {
                            let mut with_g = String::with_capacity(len + 1);
                            with_g.push_str(swapped);
                            with_g.push('g');
                            if let Some(g_syl) = lookup_valid_syllable(&with_g) {
                                insert_best_token(
                                    &mut by_pos[pos],
                                    SyllableToken {
                                        start: pos,
                                        end: pos + len,
                                        syllable: g_syl,
                                        is_abbrev: false,
                                        penalty: PENALTY_TRANSPOSE_MISSING_G,
                                        is_typo: true,
                                    },
                                );
                            }
                        }
                    }
                }

                // 3b. Single-character QWERTY adjacent-key replacement (e.g. `hap` -> `hao`, `no` -> `ni`, `mi` -> `ni`).
                for k in 0..len {
                    let orig = sb[k];
                    for &neighbor in qwerty_neighbors(orig) {
                        let mut buf = sb.to_vec();
                        buf[k] = neighbor;
                        if let Ok(cand) = std::str::from_utf8(&buf) {
                            if let Some(valid) = lookup_valid_syllable(cand) {
                                insert_best_token(
                                    &mut by_pos[pos],
                                    SyllableToken {
                                        start: pos,
                                        end: pos + len,
                                        syllable: valid,
                                        is_abbrev: false,
                                        penalty: PENALTY_QWERTY,
                                        is_typo: true,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }

        // Keep the top-ranked tokens per position to bound branching factor.
        by_pos[pos].sort_by(|a, b| {
            b.penalty
                .cmp(&a.penalty)
                .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
                .then_with(|| a.syllable.cmp(b.syllable))
        });
        if by_pos[pos].len() > MAX_TOKENS_PER_POS {
            by_pos[pos].truncate(MAX_TOKENS_PER_POS);
        }
    }

    by_pos
}

const MAX_VISITS_PER_START: usize = 180;
const MAX_EDGES_PER_START: usize = 24;

fn build_word_lattice(
    dict: &DictView<'_>,
    habits: Option<&HabitStore>,
    tokens_by_pos: &[Vec<SyllableToken>],
    n: usize,
    now_secs: u64,
) -> Vec<Vec<WordEdge>> {
    let mut edges_by_pos: Vec<Vec<WordEdge>> = vec![Vec::new(); n];
    let mut chain: Vec<&SyllableToken> = Vec::with_capacity(MAX_WORD_SYLLABLES);
    let mut initials = String::with_capacity(MAX_WORD_SYLLABLES);

    for start in 0..n {
        let mut best_for_span: HashMap<(usize, String), WordEdge> = HashMap::new();
        let mut visits = 0usize;
        let visit_cap = if n > 10 { MAX_VISITS_PER_START } else { 2_000 };
        expand_word_chains(
            dict,
            habits,
            tokens_by_pos,
            start,
            &mut chain,
            &mut initials,
            0,
            0,
            visit_cap,
            n > 10,
            &mut visits,
            now_secs,
            &mut best_for_span,
        );
        let mut list: Vec<WordEdge> = best_for_span.into_values().collect();
        list.sort_by(|a, b| b.edge_score.cmp(&a.edge_score));
        if n > 10 {
            list.truncate(MAX_EDGES_PER_START);
        }
        edges_by_pos[start] = list;
    }

    edges_by_pos
}

#[allow(clippy::too_many_arguments)]
fn expand_word_chains<'a>(
    dict: &DictView<'_>,
    habits: Option<&HabitStore>,
    tokens_by_pos: &'a [Vec<SyllableToken>],
    cur_pos: usize,
    chain: &mut Vec<&'a SyllableToken>,
    initials: &mut String,
    typo_count: usize,
    abbrev_count: usize,
    visit_cap: usize,
    prune_long: bool,
    visits: &mut usize,
    now_secs: u64,
    best_for_span: &mut HashMap<(usize, String), WordEdge>,
) {
    if cur_pos >= tokens_by_pos.len()
        || chain.len() >= MAX_WORD_SYLLABLES
        || *visits >= visit_cap
    {
        return;
    }

    for tok in &tokens_by_pos[cur_pos] {
        if *visits >= visit_cap {
            break;
        }
        let next_typos = typo_count + usize::from(tok.is_typo);
        let next_abbrevs = abbrev_count + usize::from(tok.is_abbrev);
        if prune_long && (next_typos > 1 || ((next_typos > 0 || next_abbrevs > 0) && chain.len() >= 4)) {
            continue;
        }
        let Some(first_ch) = tok.syllable.chars().next() else {
            continue;
        };
        *visits += 1;
        initials.push(first_ch);

        // Prune early using O(log I) binary search on the `.ddict` initials index (and learned words).
        let has_dict_prefix = dict.has_initials_prefix(initials);
        let has_habit_prefix = habits.is_some_and(|h| h.has_learned_initials_prefix(initials));
        if !has_dict_prefix && !has_habit_prefix {
            initials.pop();
            continue;
        }

        chain.push(tok);
        emit_matching_words(
            dict,
            habits,
            tok.end,
            chain,
            initials,
            now_secs,
            best_for_span,
        );

        if chain.len() < MAX_WORD_SYLLABLES && tok.end < tokens_by_pos.len() {
            expand_word_chains(
                dict,
                habits,
                tokens_by_pos,
                tok.end,
                chain,
                initials,
                next_typos,
                next_abbrevs,
                visit_cap,
                prune_long,
                visits,
                now_secs,
                best_for_span,
            );
        }

        chain.pop();
        initials.pop();
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_matching_words(
    dict: &DictView<'_>,
    habits: Option<&HabitStore>,
    end: usize,
    chain: &[&SyllableToken],
    initials: &str,
    now_secs: u64,
    best_for_span: &mut HashMap<(usize, String), WordEdge>,
) {
    let all_full = chain.iter().all(|t| !t.is_abbrev);
    let has_abbrev = !all_full;
    let is_typo = chain.iter().any(|t| t.is_typo);
    let token_penalty: i32 = chain.iter().map(|t| t.penalty).sum();
    let raw_spans: Vec<(usize, usize)> = chain.iter().map(|t| (t.start, t.end)).collect();

    let mut score_and_insert = |word: &str, syllables: &str, freq: i32| {
        let compact_key: String = syllables.split_whitespace().collect();
        if habits.is_some_and(|h| h.is_suppressed(&compact_key, word)) {
            return;
        }
        let habit_boost = habits
            .map(|h| h.unigram_boost(&compact_key, word, now_secs))
            .unwrap_or(0);

        let freq_unit = normalize_freq_score(freq);
        let edge_score = freq_unit - WORD_BOUNDARY_COST + token_penalty + habit_boost;

        let key = (end, word.to_owned());
        let replace = match best_for_span.get(&key) {
            Some(existing) => {
                let new_tier = candidate_tier(has_abbrev, is_typo);
                let old_tier = candidate_tier(existing.has_abbrev, existing.is_typo);
                new_tier < old_tier || (new_tier == old_tier && edge_score > existing.edge_score)
            }
            None => true,
        };
        if replace {
            best_for_span.insert(
                key,
                WordEdge {
                    end,
                    word: word.to_owned(),
                    syllables: syllables.to_owned(),
                    compact_key,
                    raw_spans: raw_spans.clone(),
                    edge_score,
                    has_abbrev,
                    is_typo,
                },
            );
        }
    };

    if all_full {
        let compact: String = chain.iter().map(|t| t.syllable).collect();
        dict.visit_exact(&compact, MAX_ENTRIES_PER_EDGE, |e| {
            if syllables_match_chain(e.syllables, chain) {
                score_and_insert(e.word, e.syllables, e.freq);
            }
        });
        if let Some(h) = habits {
            for lw in h.lookup_learned_exact(&compact) {
                if syllables_match_chain(&lw.syllables, chain) {
                    score_and_insert(&lw.word, &lw.syllables, lw.freq);
                }
            }
        }
    } else {
        let mut matched = 0usize;
        dict.visit_initials(initials, 256, |e| {
            if syllables_match_chain(e.syllables, chain) {
                score_and_insert(e.word, e.syllables, e.freq);
                matched += 1;
                if matched >= MAX_ENTRIES_PER_EDGE {
                    return false;
                }
            }
            true
        });
        if let Some(h) = habits {
            for lw in h.lookup_learned_initials(initials) {
                if syllables_match_chain(&lw.syllables, chain) {
                    score_and_insert(&lw.word, &lw.syllables, lw.freq);
                }
            }
        }
    }
}

fn normalize_freq_score(freq: i32) -> i32 {
    if freq <= 0 {
        return 0;
    }
    ((freq as f64).log10().max(0.0) * 90.0)
        .round()
        .clamp(0.0, 720.0) as i32
}

fn syllables_match_chain(syllables: &str, chain: &[&SyllableToken]) -> bool {
    let mut iter = syllables.split_whitespace();
    for tok in chain {
        let Some(syl) = iter.next() else {
            return false;
        };
        if tok.is_abbrev {
            if !syl.starts_with(tok.syllable) {
                return false;
            }
        } else if syl != tok.syllable {
            return false;
        }
    }
    iter.next().is_none()
}

fn prune_beam(beam: &mut Vec<BeamState>, width: usize) {
    if beam.len() <= 1 {
        return;
    }
    beam.sort_by(|a, b| {
        let a_tier = candidate_tier(a.has_abbrev, a.is_typo);
        let b_tier = candidate_tier(b.has_abbrev, b.is_typo);
        a_tier
            .cmp(&b_tier)
            .then_with(|| b.score.cmp(&a.score))
            .then_with(|| a.text.cmp(&b.text))
    });
    let mut deduped: Vec<BeamState> = Vec::with_capacity(beam.len().min(width));
    for state in beam.drain(..) {
        if !deduped.iter().any(|existing| existing.text == state.text) {
            deduped.push(state);
            if deduped.len() >= width {
                break;
            }
        }
    }
    *beam = deduped;
}

fn merge_candidates(
    target: &mut HashMap<(String, usize), DecodedCandidate>,
    incoming: Vec<DecodedCandidate>,
) {
    for cand in incoming {
        let key = (cand.text.clone(), cand.matched_len);
        let replace = match target.get(&key) {
            Some(existing) => {
                let new_tier = candidate_tier(cand.has_abbrev, cand.is_typo);
                let old_tier = candidate_tier(existing.has_abbrev, existing.is_typo);
                new_tier < old_tier || (new_tier == old_tier && cand.score > existing.score)
            }
            None => true,
        };
        if replace {
            target.insert(key, cand);
        }
    }
}

fn insert_best_token(list: &mut Vec<SyllableToken>, tok: SyllableToken) {
    if let Some(existing) = list
        .iter_mut()
        .find(|t| t.end == tok.end && t.syllable == tok.syllable && t.is_abbrev == tok.is_abbrev)
    {
        if (!tok.is_typo && existing.is_typo)
            || (tok.is_typo == existing.is_typo && tok.penalty > existing.penalty)
        {
            existing.is_typo = tok.is_typo;
            existing.penalty = tok.penalty;
        }
    } else {
        list.push(tok);
    }
}

fn format_raw_spans(input: &str, spans: &[(usize, usize)], canonical: &[String]) -> String {
    if spans.is_empty() {
        return canonical.join("'");
    }
    let mut parts = Vec::with_capacity(spans.len());
    for &(s, e) in spans {
        if s < e && e <= input.len() {
            parts.push(&input[s..e]);
        }
    }
    if parts.is_empty() {
        canonical.join("'")
    } else {
        parts.join("'")
    }
}

fn collapse_repeated_ascii(input: &str) -> Option<String> {
    let mut out = String::with_capacity(input.len());
    let mut prev: Option<u8> = None;
    let mut changed = false;
    for b in input.bytes() {
        if prev == Some(b) {
            changed = true;
            continue;
        }
        out.push(b as char);
        prev = Some(b);
    }
    if changed {
        Some(out)
    } else {
        None
    }
}

fn starts_with_plausible_syllable(s: &str) -> bool {
    let max_len = s.len().min(6);
    for len in (1..=max_len).rev() {
        if is_valid_syllable(&s[..len]) {
            return true;
        }
    }
    if s.len() >= 3 && s.as_bytes()[2] == b'n' {
        let mut with_g = String::from(&s[..3]);
        with_g.push('g');
        if is_valid_syllable(&with_g) {
            return true;
        }
    }
    false
}

fn valid_single_initial(b: u8) -> Option<&'static str> {
    match b {
        b'b' => Some("b"),
        b'p' => Some("p"),
        b'm' => Some("m"),
        b'f' => Some("f"),
        b'd' => Some("d"),
        b't' => Some("t"),
        b'n' => Some("n"),
        b'l' => Some("l"),
        b'g' => Some("g"),
        b'k' => Some("k"),
        b'h' => Some("h"),
        b'j' => Some("j"),
        b'q' => Some("q"),
        b'x' => Some("x"),
        b'r' => Some("r"),
        b'z' => Some("z"),
        b'c' => Some("c"),
        b's' => Some("s"),
        b'y' => Some("y"),
        b'w' => Some("w"),
        _ => None,
    }
}

fn valid_digraph_initial(s: &str) -> Option<&'static str> {
    match s {
        "zh" => Some("zh"),
        "ch" => Some("ch"),
        "sh" => Some("sh"),
        _ => None,
    }
}

/// Expands a valid syllable into all enabled fuzzy-pinyin equivalents (excluding itself).
fn expand_fuzzy_syllable(syl: &'static str, fuzzy: FuzzyConfig) -> Vec<&'static str> {
    let mut stage1 = vec![syl.to_owned()];

    // Initial fuzzy rules: z/zh, c/ch, s/sh, l/n.
    if fuzzy.z_zh {
        if let Some(rest) = syl.strip_prefix("zh") {
            stage1.push(format!("z{rest}"));
        } else if let Some(rest) = syl.strip_prefix('z') {
            stage1.push(format!("zh{rest}"));
        }
    }
    if fuzzy.c_ch {
        if let Some(rest) = syl.strip_prefix("ch") {
            stage1.push(format!("c{rest}"));
        } else if let Some(rest) = syl.strip_prefix('c') {
            stage1.push(format!("ch{rest}"));
        }
    }
    if fuzzy.s_sh {
        if let Some(rest) = syl.strip_prefix("sh") {
            stage1.push(format!("s{rest}"));
        } else if let Some(rest) = syl.strip_prefix('s') {
            stage1.push(format!("sh{rest}"));
        }
    }
    if fuzzy.l_n {
        if let Some(rest) = syl.strip_prefix('l') {
            stage1.push(format!("n{rest}"));
        } else if let Some(rest) = syl.strip_prefix('n') {
            stage1.push(format!("l{rest}"));
        }
    }

    // Final fuzzy rules: in/ing, en/eng, an/ang (applied over stage1 so initial+final fuzzy compose).
    let mut stage2 = stage1.clone();
    for s in &stage1 {
        if fuzzy.in_ing {
            if let Some(stem) = s.strip_suffix("ing") {
                stage2.push(format!("{stem}in"));
            } else if let Some(stem) = s.strip_suffix("in") {
                stage2.push(format!("{stem}ing"));
            }
        }
        if fuzzy.en_eng {
            if let Some(stem) = s.strip_suffix("eng") {
                stage2.push(format!("{stem}en"));
            } else if let Some(stem) = s.strip_suffix("en") {
                stage2.push(format!("{stem}eng"));
            }
        }
        if fuzzy.an_ang {
            if let Some(stem) = s.strip_suffix("ang") {
                stage2.push(format!("{stem}an"));
            } else if let Some(stem) = s.strip_suffix("an") {
                stage2.push(format!("{stem}ang"));
            }
        }
    }

    let mut out = Vec::new();
    for cand in stage2 {
        if cand == syl {
            continue;
        }
        if let Some(valid) = lookup_valid_syllable(&cand) {
            if !out.contains(&valid) {
                out.push(valid);
            }
        }
    }
    out
}

/// Standard US QWERTY keyboard adjacency map for soft typo correction.
fn qwerty_neighbors(b: u8) -> &'static [u8] {
    match b {
        b'q' => b"wa",
        b'w' => b"qeas",
        b'e' => b"wrsd",
        b'r' => b"etdf",
        b't' => b"ryfg",
        b'y' => b"tugh",
        b'u' => b"yihj",
        b'i' => b"uojk",
        b'o' => b"ipkl",
        b'p' => b"ol",
        b'a' => b"qwsz",
        b's' => b"qweadzx",
        b'd' => b"wersfxc",
        b'f' => b"ertdgcv",
        b'g' => b"rtyfhvb",
        b'h' => b"tyugjbn",
        b'j' => b"yuihknm",
        b'k' => b"uiojlm",
        b'l' => b"iopk",
        b'z' => b"asx",
        b'x' => b"zsdc",
        b'c' => b"xdfv",
        b'v' => b"cfgb",
        b'b' => b"vghn",
        b'n' => b"bhjm",
        b'm' => b"njk",
        _ => b"",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dict_format::CompiledDict;
    use crate::SpecialFontStyle;

    fn starter_dict() -> CompiledDict {
        CompiledDict::from_starter()
    }

    #[test]
    fn full_and_mixed_initialism_decode_in_unified_lattice() {
        let dict = starter_dict();
        let view = dict.view();
        let cfg = DecoderConfig::default();

        let nihao = LatticeDecoder::decode(&view, None, None, "nihao", 1_000, &cfg);
        assert_eq!(nihao.candidates[0].text, "你好");
        assert_eq!(nihao.formatted_preedit, "ni'hao");

        let nh = LatticeDecoder::decode(&view, None, None, "nh", 1_000, &cfg);
        assert_eq!(nh.candidates[0].text, "你好");

        let nhao = LatticeDecoder::decode(&view, None, None, "nhao", 1_000, &cfg);
        assert_eq!(nhao.candidates[0].text, "你好");

        let jiuzd = LatticeDecoder::decode(&view, None, None, "jiuzd", 1_000, &cfg);
        assert_eq!(jiuzd.candidates[0].text, "就知道");

        let yxlm = LatticeDecoder::decode(&view, None, None, "yxlm", 1_000, &cfg);
        assert_eq!(yxlm.candidates[0].text, "英雄联盟");

        // Mixed missing-g + initials: `zhonjy` -> `zhong` + `j*` + `y*`
        let zhonjy = LatticeDecoder::decode(&view, None, None, "zhonjy", 1_000, &cfg);
        assert!(
            zhonjy
                .candidates
                .iter()
                .take(3)
                .any(|c| c.text == "中间页" || c.text == "中教育"),
            "unexpected zhonjy candidates: {:?}",
            zhonjy.candidates
        );
    }

    #[test]
    fn typo_correction_handles_transposition_qwerty_and_duplicate_collapse() {
        let dict = starter_dict();
        let view = dict.view();
        let cfg = DecoderConfig::default();

        // Adjacent transposition: `nihoa` -> `你好`, `gno` -> `工`/`公`
        let nihoa = LatticeDecoder::decode(&view, None, None, "nihoa", 1_000, &cfg);
        assert_eq!(nihoa.candidates[0].text, "你好");

        let gno = LatticeDecoder::decode(&view, None, None, "gno", 1_000, &cfg);
        assert!(
            gno.candidates.iter().take(3).any(|c| c.text == "工" || c.text == "公"),
            "unexpected gno candidates: {:?}",
            gno.candidates
        );

        // Duplicate letter collapse: `nihhaoo` -> `你好`
        let dup = LatticeDecoder::decode(&view, None, None, "nihhaoo", 1_000, &cfg);
        assert_eq!(dup.candidates[0].text, "你好");

        // QWERTY adjacent-key substitution: `nihap` (`p`->`o`), `nohao` (`o`->`i`) -> `你好`
        let qwerty1 = LatticeDecoder::decode(&view, None, None, "nihap", 1_000, &cfg);
        assert_eq!(qwerty1.candidates[0].text, "你好");
        let qwerty2 = LatticeDecoder::decode(&view, None, None, "nohao", 1_000, &cfg);
        assert_eq!(qwerty2.candidates[0].text, "你好");
    }

    #[test]
    fn fuzzy_pinyin_and_missing_trailing_g_work() {
        let dict = starter_dict();
        let view = dict.view();

        let fuzzy_cfg = DecoderConfig {
            scheme: PinyinScheme::FullPinyin,
            fuzzy: FuzzyConfig::all(),
            enable_typo_correction: true,
            mixed_english: true,
            chinese_punctuation: true,
            special_font: SpecialFontStyle::Normal,
            max_candidates: 7,
        };

        // z/zh, c/ch, s/sh, l/n, in/ing, en/eng, an/ang
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "zongwen", 1_000, &fuzzy_cfg).candidates[0]
                .text,
            "中文"
        );
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "cengxu", 1_000, &fuzzy_cfg).candidates[0]
                .text,
            "程序"
        );
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "surufa", 1_000, &fuzzy_cfg).candidates[0]
                .text,
            "输入法"
        );
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "lihao", 1_000, &fuzzy_cfg).candidates[0]
                .text,
            "你好"
        );
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "yinwen", 1_000, &fuzzy_cfg).candidates[0]
                .text,
            "英文"
        );
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "penyou", 1_000, &fuzzy_cfg).candidates[0]
                .text,
            "朋友"
        );
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "fanan", 1_000, &fuzzy_cfg).candidates[0]
                .text,
            "方案"
        );

        // Missing trailing 'g': `zhon` -> `中`, `wanji` -> both `玩机` and `忘记`
        let default_cfg = DecoderConfig::default();
        let zhon = LatticeDecoder::decode(&view, None, None, "zhon", 1_000, &default_cfg);
        assert_eq!(zhon.candidates[0].text, "中");

        let wanji = LatticeDecoder::decode(&view, None, None, "wanji", 1_000, &default_cfg);
        assert!(wanji.candidates.iter().take(4).any(|c| c.text == "玩机"));
        assert!(wanji.candidates.iter().take(4).any(|c| c.text == "忘记"));
    }

    #[test]
    fn three_shuangpin_schemes_decode_words_through_unified_lattice() {
        let dict = starter_dict();
        let view = dict.view();

        let xh = DecoderConfig {
            scheme: PinyinScheme::Xiaohe,
            ..DecoderConfig::default()
        };
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "nihc", 1_000, &xh).candidates[0].text,
            "你好"
        );
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "ulpb", 1_000, &xh).candidates[0].text,
            "双拼"
        );

        let zrm = DecoderConfig {
            scheme: PinyinScheme::Ziranma,
            ..DecoderConfig::default()
        };
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "nihk", 1_000, &zrm).candidates[0].text,
            "你好"
        );
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "udpn", 1_000, &zrm).candidates[0].text,
            "双拼"
        );

        let ms = DecoderConfig {
            scheme: PinyinScheme::Microsoft,
            ..DecoderConfig::default()
        };
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "p;mu", 1_000, &ms).candidates[0].text,
            "屏幕"
        );
        assert_eq!(
            LatticeDecoder::decode(&view, None, None, "wzrr", 1_000, &ms).candidates[0].text,
            "微软"
        );
    }

    #[test]
    fn habit_store_boost_suppression_and_bigram_influence_decoder_ranking() {
        let dict = starter_dict();
        let view = dict.view();
        let cfg = DecoderConfig::default();
        let mut habits = HabitStore::in_memory();

        // Repeatedly selecting `拟好` promotes it above `你好`.
        for t in 0..4 {
            habits.record_commit_at("nihao", "ni hao", "拟好", None, 1_000 + t);
        }
        let boosted = LatticeDecoder::decode(&view, Some(&habits), None, "nihao", 1_010, &cfg);
        assert_eq!(boosted.candidates[0].text, "拟好");

        // `demote_or_delete` suppresses `拟好` so `你好` immediately returns to #1.
        habits.demote_or_delete("nihao", "拟好");
        let after_del = LatticeDecoder::decode(&view, Some(&habits), None, "nihao", 1_020, &cfg);
        assert_eq!(after_del.candidates[0].text, "你好");
        assert!(!after_del.candidates.iter().any(|c| c.text == "拟好"));

        // Bigram context promotes `视角` over `世界` when preceded by `游戏`.
        for t in 0..4 {
            habits.record_commit_at("shijie", "shi jie", "视角", Some("游戏"), 2_000 + t);
        }
        let with_ctx = LatticeDecoder::decode(&view, Some(&habits), Some("游戏"), "shijie", 2_010, &cfg);
        assert_eq!(with_ctx.candidates[0].text, "视角");
    }

    #[test]
    fn single_char_habits_never_overpower_dictionary_word() {
        let records = [
            ("显示", "xian shi", 900),
            ("现实", "xian shi", 800),
            ("先", "xian", 950),
            ("示", "shi", 950),
            ("是", "shi", 980),
            ("你好", "ni hao", 950),
            ("你", "ni", 980),
            ("好", "hao", 980),
        ];
        let bytes = CompiledDict::compile_records(records.iter().copied());
        let dict = CompiledDict::from_bytes(bytes).expect("valid dict");
        let view = dict.view();
        let cfg = DecoderConfig::default();

        let mut habits = HabitStore::in_memory();
        habits.record_commit_at("xian", "xian", "先", None, 1_000);
        habits.record_commit_at("shi", "shi", "是", None, 1_001);
        habits.record_commit_at("ni", "ni", "你", None, 1_002);
        habits.record_commit_at("hao", "hao", "好", None, 1_003);

        let xs = LatticeDecoder::decode(&view, Some(&habits), None, "xianshi", 1_010, &cfg);
        assert_eq!(xs.candidates[0].text, "显示", "got: {:?}", xs.candidates);

        let nh = LatticeDecoder::decode(&view, Some(&habits), None, "nihao", 1_010, &cfg);
        assert_eq!(nh.candidates[0].text, "你好", "got: {:?}", nh.candidates);
    }

    #[test]
    fn next_word_recommendation_pins_to_slot_three() {
        let records = [
            ("显示", "xian shi", 950),
            ("现实", "xian shi", 880),
            ("xian", "xian", 500),
            ("世界", "shi jie", 900),
            ("视角", "shi jiao", 800),
            ("时间", "shi jian", 850),
            ("是吧", "shi ba", 700),
            ("事迹", "shi ji", 820),
            ("实际", "shi ji", 860),
            ("时机", "shi ji", 840),
        ];
        let bytes = CompiledDict::compile_records(records.iter().copied());
        let dict = CompiledDict::from_bytes(bytes).expect("valid dict");
        let view = dict.view();
        let cfg = DecoderConfig::default();

        // 1) Continuation recommendation extending top candidate `显示` -> `显示器` at Slot #3 (index 2).
        let xs = LatticeDecoder::decode(&view, None, None, "xianshi", 1_000, &cfg);
        assert_eq!(xs.candidates[0].text, "显示");
        assert_eq!(xs.candidates[1].text, "现实");
        assert_eq!(xs.candidates[2].text, "显示器");
        assert_eq!(xs.candidates[2].comment.as_deref(), Some("荐"));

        // 2) Context bigram recommendation from `prev_word` promotes an existing lower-ranked
        //    candidate strictly to Slot #3 (index 2) without overriding #1 or #2.
        let mut habits = HabitStore::in_memory();
        habits.record_commit_at("shiji", "shi ji", "实际", None, 900);
        habits.record_commit_at("shiji", "shi ji", "时机", None, 901);
        habits.record_commit_at("shiji", "shi ji", "事迹", Some("历史"), 1_000);
        // Stronger frequency gap ensures `事迹` stays naturally below #1/#2 until Slot #3 promotion.
        let records2 = [
            ("实际", "shi ji", 1200),
            ("时机", "shi ji", 1150),
            ("事迹", "shi ji", 400),
            ("四季", "si ji", 900),
        ];
        let bytes2 = CompiledDict::compile_records(records2.iter().copied());
        let dict2 = CompiledDict::from_bytes(bytes2).expect("valid dict2");
        let view2 = dict2.view();
        let mut habits2 = HabitStore::in_memory();
        habits2.record_commit_at("shiji", "shi ji", "事迹", Some("历史"), 1_000);
        // Use bigram-only boost test via `apply_slot_three_recommendation` + real prior (`显示` -> `出来`).
        let ctx_records = [
            ("出来", "chu lai", 400),
            ("处来", "chu lai", 1000),
            ("初来", "chu lai", 950),
        ];
        let ctx_dict = CompiledDict::from_bytes(CompiledDict::compile_records(
            ctx_records.iter().copied(),
        ))
        .expect("ctx dict");
        let ctx = LatticeDecoder::decode(&ctx_dict.view(), None, Some("显示"), "chulai", 1_010, &cfg);
        assert_eq!(ctx.candidates[0].text, "处来");
        assert_eq!(ctx.candidates[1].text, "初来");
        assert_eq!(ctx.candidates[2].text, "出来");
        assert_eq!(ctx.candidates[2].comment.as_deref(), Some("荐"));
        let _ = (view2, habits, habits2);
    }

    #[test]
    fn english_words_like_what_are_not_mangled_into_pinyin_fragments() {
        let dict = starter_dict();
        let view = dict.view();
        let cfg = DecoderConfig::default();

        let what = LatticeDecoder::decode(&view, None, None, "what", 1_000, &cfg);
        assert_eq!(what.formatted_preedit, "what");
        assert_eq!(what.candidates[0].text, "what");

        let wha = LatticeDecoder::decode(&view, None, None, "wha", 1_000, &cfg);
        assert_eq!(wha.formatted_preedit, "wha");
        assert_eq!(wha.candidates[0].text, "what");

        let github = LatticeDecoder::decode(&view, None, None, "GitHub", 1_000, &cfg);
        assert_eq!(github.formatted_preedit, "GitHub");
        assert_eq!(github.candidates[0].text, "GitHub");

        let cs2 = LatticeDecoder::decode(&view, None, None, "cs2", 1_000, &cfg);
        assert_eq!(cs2.formatted_preedit, "cs2");
        assert_eq!(cs2.candidates[0].text, "CS2");
    }

    #[test]
    fn typo_correction_ranks_strictly_behind_exact_matches() {
        let dict = starter_dict();
        let view = dict.view();
        let cfg = DecoderConfig::default();

        // Exact pinyin `nihai` keeps canonical preedit and places every Tier-0 exact match before hard typos.
        let nihai = LatticeDecoder::decode(&view, None, None, "nihai", 1_000, &cfg);
        assert_eq!(nihai.formatted_preedit, "ni'hai");
        assert!(!nihai.candidates.is_empty());
        let first_typo = nihai.candidates.iter().position(|c| c.is_typo && c.matched_len == 5);
        let last_exact = nihai
            .candidates
            .iter()
            .rposition(|c| !c.has_abbrev && !c.is_typo && c.matched_len == 5);
        if let (Some(lt), Some(le)) = (first_typo, last_exact) {
            assert!(
                le < lt,
                "Tier-0 exact full-span candidates must precede typo candidates: {:?}",
                nihai.candidates
            );
        }
        if let Some(nihao_cand) = nihai.candidates.iter().find(|c| c.text == "你好") {
            assert!(nihao_cand.is_typo);
        }

        // Exact `wanji` -> `玩机` strictly precedes missing-g `忘记`, while `忘记` remains in top 4.
        let wanji = LatticeDecoder::decode(&view, None, None, "wanji", 1_000, &cfg);
        let idx_exact = wanji.candidates.iter().position(|c| c.text == "玩机").expect("exact 玩机");
        let idx_missing_g = wanji.candidates.iter().position(|c| c.text == "忘记").expect("missing-g 忘记");
        assert!(!wanji.candidates[idx_exact].is_typo);
        assert!(
            idx_exact < idx_missing_g,
            "exact 玩机 must rank ahead of missing-g 忘记: {:?}",
            wanji.candidates
        );
        assert!(
            idx_missing_g < 4,
            "missing-g 忘记 should remain reachable in top 4: {:?}",
            wanji.candidates
        );
    }

    #[test]
    fn single_syllable_returns_all_characters_beyond_five_pages() {
        // Build a synthetic dictionary with 45 distinct single-char `shi` entries
        // (including `示` at rank 30 and `施` at rank 40) plus fuzzy `si` entries.
        let mut records: Vec<(String, String, i32)> = Vec::new();
        for i in 0..45 {
            let ch = match i {
                29 => "示".to_owned(),
                39 => "施".to_owned(),
                _ => char::from_u32(0x4E00 + i as u32).unwrap().to_string(),
            };
            records.push((ch, "shi".to_owned(), 1000 - i * 10));
        }
        records.push(("四".to_owned(), "si".to_owned(), 995));
        records.push(("思".to_owned(), "si".to_owned(), 985));

        let bytes = CompiledDict::compile_records(
            records.iter().map(|(w, s, f)| (w.as_str(), s.as_str(), *f)),
        );
        let dict = CompiledDict::from_bytes(bytes).expect("valid synthetic dict");
        let view = dict.view();

        for fuzzy in [false, true] {
            let cfg = DecoderConfig {
                scheme: PinyinScheme::FullPinyin,
                fuzzy: FuzzyConfig::from_flags(fuzzy, true),
                enable_typo_correction: true,
                mixed_english: true,
                chinese_punctuation: true,
                special_font: SpecialFontStyle::Normal,
                max_candidates: 7,
            };
            let res = LatticeDecoder::decode(&view, None, None, "shi", 1_000, &cfg);
            assert!(
                res.candidates.len() >= 45,
                "expected >= 45 candidates (>5 pages) for fuzzy={fuzzy}, got {}",
                res.candidates.len()
            );
            let idx_shi_30 = res.candidates.iter().position(|c| c.text == "示").expect("示 must exist");
            let idx_shi_40 = res.candidates.iter().position(|c| c.text == "施").expect("施 must exist");
            if fuzzy {
                let idx_fuzzy = res.candidates.iter().position(|c| c.text == "四").expect("fuzzy 四");
                assert!(
                    idx_shi_30 < idx_fuzzy && idx_shi_40 < idx_fuzzy,
                    "exact `shi` chars must rank ahead of fuzzy `si` (示@{idx_shi_30}, 施@{idx_shi_40}, 四@{idx_fuzzy})"
                );
            }
        }
    }

    #[test]
    fn long_sentence_decodes_fast_under_budget() {
        let dict = CompiledDict::from_starter();
        let view = dict.view();
        let cfg = DecoderConfig {
            scheme: PinyinScheme::FullPinyin,
            fuzzy: FuzzyConfig::all(),
            enable_typo_correction: true,
            mixed_english: true,
            chinese_punctuation: true,
            special_font: SpecialFontStyle::Normal,
            max_candidates: 7,
        };
        let t0 = std::time::Instant::now();
        let res = LatticeDecoder::decode(
            &view,
            None,
            None,
            "womendeshurufazaiyouxilimianyeshifeichangliuchangde",
            1_000,
            &cfg,
        );
        let elapsed_ms = t0.elapsed().as_millis();
        assert!(!res.candidates.is_empty());
        assert!(
            elapsed_ms < 250,
            "long sentence decode took {elapsed_ms}ms (must stay well under 250ms)"
        );
    }

    #[test]
    fn shi_ranks_common_characters_above_rare_chars() {
        let records = [
            ("是", "shi", 31_422_712),
            ("时", "shi", 8_207_119),
            ("事", "shi", 4_729_336),
            ("实", "shi", 2_616_492),
            ("十", "shi", 2_567_177),
            ("使", "shi", 1_415_240),
            ("市", "shi", 712_352),
            ("式", "shi", 600_521),
            ("媞", "shi", 1_080),
        ];
        let dict = CompiledDict::from_bytes(CompiledDict::compile_records(records.iter().copied()))
            .expect("valid dict");
        let res = LatticeDecoder::decode(&dict.view(), None, None, "shi", 1_000, &DecoderConfig::default());
        assert_eq!(res.candidates[0].text, "是", "got: {:?}", res.candidates);
        assert!(
            !res.candidates.iter().take(7).any(|c| c.text == "媞"),
            "rare char 媞 must not appear on page 1: {:?}",
            res.candidates
        );
    }

    #[test]
    fn dazixiguan_prefers_multi_char_words_even_with_single_char_habits() {
        let records = [
            ("打", "da", 2_882_337),
            ("自", "zi", 7_261_699),
            ("字", "zi", 906_615),
            ("吸", "xi", 431_549),
            ("习", "xi", 487_160),
            ("关", "guan", 1_675_433),
            ("打字", "da zi", 70_320),
            ("习惯", "xi guan", 500_437),
        ];
        let dict = CompiledDict::from_bytes(CompiledDict::compile_records(records.iter().copied()))
            .expect("valid dict");
        let mut habits = HabitStore::in_memory();
        habits.record_commit_at("da", "da", "打", None, 1_000);
        habits.record_commit_at("zi", "zi", "自", None, 1_001);
        let res = LatticeDecoder::decode(
            &dict.view(),
            Some(&habits),
            None,
            "dazixiguan",
            1_010,
            &DecoderConfig::default(),
        );
        assert_eq!(res.candidates[0].text, "打字习惯", "got: {:?}", res.candidates);
    }

    #[test]
    fn slot_three_uses_dict_prefix_association_when_no_prior() {
        let records = [
            ("星云", "xing yun", 900),
            ("幸运", "xing yun", 850),
            ("星云图", "xing yun tu", 12_000),
            ("星云赏", "xing yun shang", 2_000),
        ];
        let dict = CompiledDict::from_bytes(CompiledDict::compile_records(records.iter().copied()))
            .expect("valid dict");
        let res = LatticeDecoder::decode(
            &dict.view(),
            None,
            None,
            "xingyun",
            1_000,
            &DecoderConfig::default(),
        );
        assert_eq!(res.candidates[0].text, "星云");
        assert_eq!(res.candidates[1].text, "幸运");
        assert_eq!(res.candidates[2].text, "星云图");
        assert_eq!(res.candidates[2].comment.as_deref(), Some("荐"));
    }

    #[test]
    fn learned_english_word_recalls_on_prefix_after_single_commit() {
        let records = [
            ("啊", "a", 500_000),
            ("安", "an", 400_000),
            ("题", "ti", 300_000),
        ];
        let dict = CompiledDict::from_bytes(CompiledDict::compile_records(records.iter().copied()))
            .expect("valid dict");
        let mut habits = HabitStore::in_memory();
        habits.record_english_commit("antigravity", "antigravity", 1_000);
        let res = LatticeDecoder::decode(
            &dict.view(),
            Some(&habits),
            None,
            "antigr",
            1_005,
            &DecoderConfig::default(),
        );
        assert!(
            res.candidates.iter().take(4).any(|c| c.text == "antigravity"),
            "expected antigravity in top 4 for 'antigr', got {:?}",
            res.candidates.iter().take(6).map(|c| &c.text).collect::<Vec<_>>()
        );
    }
}
