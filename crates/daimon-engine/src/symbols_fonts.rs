// SPDX-License-Identifier: Apache-2.0
//! Zero-dependency punctuation symbol palette, slash command decoder, and
//! Unicode special font style converter for Daimon IME.

use crate::decoder::{DecodeResult, DecodedCandidate};

/// Supported Unicode special font / text ornament styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpecialFontStyle {
    #[default]
    Normal,
    Gothic,
    Script,
    DoubleStruck,
    BoldItalic,
    Monospace,
    Circled,
    SmallCaps,
    Fullwidth,
    OrnamentLuna,
}

impl SpecialFontStyle {
    pub const ALL: [Self; 10] = [
        Self::Normal,
        Self::Gothic,
        Self::Script,
        Self::DoubleStruck,
        Self::BoldItalic,
        Self::Monospace,
        Self::Circled,
        Self::SmallCaps,
        Self::Fullwidth,
        Self::OrnamentLuna,
    ];

    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "gothic" | "fraktur" => Self::Gothic,
            "script" | "cursive" => Self::Script,
            "double_struck" | "doublestruck" | "blackboard" => Self::DoubleStruck,
            "bold_italic" | "bolditalic" => Self::BoldItalic,
            "monospace" | "mono" => Self::Monospace,
            "circled" | "circle" => Self::Circled,
            "small_caps" | "smallcaps" => Self::SmallCaps,
            "fullwidth" | "full" => Self::Fullwidth,
            "ornament_luna" | "luna" | "ornament" => Self::OrnamentLuna,
            _ => Self::Normal,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Gothic => "gothic",
            Self::Script => "script",
            Self::DoubleStruck => "double_struck",
            Self::BoldItalic => "bold_italic",
            Self::Monospace => "monospace",
            Self::Circled => "circled",
            Self::SmallCaps => "small_caps",
            Self::Fullwidth => "fullwidth",
            Self::OrnamentLuna => "ornament_luna",
        }
    }

    pub fn display_name_for(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::Normal, false) => "默认",
            (Self::Gothic, false) => "哥特",
            (Self::Script, false) => "花体",
            (Self::DoubleStruck, false) => "空心",
            (Self::BoldItalic, false) => "粗斜",
            (Self::Monospace, false) => "等宽",
            (Self::Circled, false) => "圆圈",
            (Self::SmallCaps, false) => "小大写",
            (Self::Fullwidth, false) => "全角",
            (Self::OrnamentLuna, false) => "星月",
            (Self::Normal, true) => "Default",
            (Self::Gothic, true) => "Gothic",
            (Self::Script, true) => "Script",
            (Self::DoubleStruck, true) => "Double",
            (Self::BoldItalic, true) => "BoldIt",
            (Self::Monospace, true) => "Mono",
            (Self::Circled, true) => "Circled",
            (Self::SmallCaps, true) => "SmallCap",
            (Self::Fullwidth, true) => "Fullwid",
            (Self::OrnamentLuna, true) => "Luna",
        }
    }

    pub fn sample_glyph(self) -> &'static str {
        match self {
            Self::Normal => "A",
            Self::Gothic => "𝕬",
            Self::Script => "𝓐",
            Self::DoubleStruck => "𝔸",
            Self::BoldItalic => "𝑨",
            Self::Monospace => "𝙰",
            Self::Circled => "Ⓐ",
            Self::SmallCaps => "ᴀ",
            Self::Fullwidth => "Ａ",
            Self::OrnamentLuna => "✦",
        }
    }

    pub fn short_comment(self) -> &'static str {
        self.display_name_for(false)
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&s| s == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }
}

/// Converts text into the requested Unicode special font style.
/// Leaves non-ASCII characters (such as CJK Hanzi) untouched except for
/// `OrnamentLuna`, which decorates non-empty trimmed text with `✦ ... ✦`.
pub fn transform_special_font(text: &str, style: SpecialFontStyle) -> String {
    if text.is_empty() || style == SpecialFontStyle::Normal {
        return text.to_owned();
    }
    if style == SpecialFontStyle::OrnamentLuna {
        return format!("✦ {text} ✦");
    }

    let mut out = String::with_capacity(text.len() * 4);
    for ch in text.chars() {
        let mapped = match style {
            SpecialFontStyle::Normal | SpecialFontStyle::OrnamentLuna => ch,
            SpecialFontStyle::Gothic => map_gothic(ch),
            SpecialFontStyle::Script => map_script(ch),
            SpecialFontStyle::DoubleStruck => map_double_struck(ch),
            SpecialFontStyle::BoldItalic => map_bold_italic(ch),
            SpecialFontStyle::Monospace => map_monospace(ch),
            SpecialFontStyle::Circled => map_circled(ch),
            SpecialFontStyle::SmallCaps => map_small_caps(ch),
            SpecialFontStyle::Fullwidth => map_fullwidth(ch),
        };
        out.push(mapped);
    }
    out
}

fn map_gothic(ch: char) -> char {
    match ch {
        'A'..='Z' => char::from_u32(0x1D56C + (ch as u32 - 'A' as u32)).unwrap_or(ch),
        'a'..='z' => char::from_u32(0x1D586 + (ch as u32 - 'a' as u32)).unwrap_or(ch),
        _ => ch,
    }
}

fn map_script(ch: char) -> char {
    match ch {
        'A'..='Z' => char::from_u32(0x1D4D0 + (ch as u32 - 'A' as u32)).unwrap_or(ch),
        'a'..='z' => char::from_u32(0x1D4EA + (ch as u32 - 'a' as u32)).unwrap_or(ch),
        _ => ch,
    }
}

fn map_double_struck(ch: char) -> char {
    match ch {
        // Unicode BMP reserved exceptions for blackboard bold capitals
        'C' => 'ℂ',
        'H' => 'ℍ',
        'N' => 'ℕ',
        'P' => 'ℙ',
        'Q' => 'ℚ',
        'R' => 'ℝ',
        'Z' => 'ℤ',
        'A'..='Z' => char::from_u32(0x1D538 + (ch as u32 - 'A' as u32)).unwrap_or(ch),
        'a'..='z' => char::from_u32(0x1D552 + (ch as u32 - 'a' as u32)).unwrap_or(ch),
        '0'..='9' => char::from_u32(0x1D7D8 + (ch as u32 - '0' as u32)).unwrap_or(ch),
        _ => ch,
    }
}

fn map_bold_italic(ch: char) -> char {
    match ch {
        'A'..='Z' => char::from_u32(0x1D468 + (ch as u32 - 'A' as u32)).unwrap_or(ch),
        'a'..='z' => char::from_u32(0x1D482 + (ch as u32 - 'a' as u32)).unwrap_or(ch),
        _ => ch,
    }
}

fn map_monospace(ch: char) -> char {
    match ch {
        'A'..='Z' => char::from_u32(0x1D670 + (ch as u32 - 'A' as u32)).unwrap_or(ch),
        'a'..='z' => char::from_u32(0x1D68A + (ch as u32 - 'a' as u32)).unwrap_or(ch),
        '0'..='9' => char::from_u32(0x1D7F6 + (ch as u32 - '0' as u32)).unwrap_or(ch),
        _ => ch,
    }
}

fn map_circled(ch: char) -> char {
    match ch {
        'A'..='Z' => char::from_u32(0x24B6 + (ch as u32 - 'A' as u32)).unwrap_or(ch),
        'a'..='z' => char::from_u32(0x24D0 + (ch as u32 - 'a' as u32)).unwrap_or(ch),
        '0' => '⓪',
        '1'..='9' => char::from_u32(0x2460 + (ch as u32 - '1' as u32)).unwrap_or(ch),
        _ => ch,
    }
}

fn map_small_caps(ch: char) -> char {
    const TABLE: [char; 26] = [
        'ᴀ', 'ʙ', 'ᴄ', 'ᴅ', 'ᴇ', 'ꜰ', 'ɢ', 'ʜ', 'ɪ', 'ᴊ', 'ᴋ', 'ʟ', 'ᴍ',
        'ɴ', 'ᴏ', 'ᴘ', 'ǫ', 'ʀ', 'ꜱ', 'ᴛ', 'ᴜ', 'ᴠ', 'ᴡ', 'x', 'ʏ', 'ᴢ',
    ];
    match ch {
        'a'..='z' => TABLE[(ch as u8 - b'a') as usize],
        'A'..='Z' => TABLE[(ch as u8 - b'A') as usize],
        _ => ch,
    }
}

fn map_fullwidth(ch: char) -> char {
    match ch {
        ' ' => '\u{3000}',
        '!'..='~' => char::from_u32(0xFF01 + (ch as u32 - '!' as u32)).unwrap_or(ch),
        _ => ch,
    }
}

// =============================================================================
// Curated Symbol & Punctuation Categories
// =============================================================================

const CAT_BD: &[&str] = &[
    "，", "。", "、", "；", "：", "？", "！", "……", "——", "～", "·", "《》", "「」", "『』",
    "【】", "〖〗", "〔〕", "（）", "“”", "‘’", "《", "》", "「", "」", "【", "】",
];

const CAT_FH: &[&str] = &[
    "✦", "✧", "★", "☆", "☾", "☽", "❖", "◈", "◇", "◆", "※", "§", "†", "‡", "•", "◦", "♥", "♡",
    "♪", "♫", "☀", "☁", "☂", "☃", "♛", "♚", "✓", "✕",
];

const CAT_JT: &[&str] = &[
    "→", "←", "↑", "↓", "↔", "↕", "↗", "↘", "↙", "↖", "⇒", "⇐", "⇑", "⇓", "⇔", "➔", "➜",
    "➤", "↩", "↪",
];

const CAT_SX: &[&str] = &[
    "±", "×", "÷", "≠", "≈", "≤", "≥", "∞", "√", "∑", "∏", "∫", "∂", "∆", "∇", "∈", "∉", "∩",
    "∪", "⊂", "⊥", "∥", "∠", "°", "‰",
];

const CAT_XH: &[&str] = &[
    "①", "②", "③", "④", "⑤", "⑥", "⑦", "⑧", "⑨", "⑩", "Ⅰ", "Ⅱ", "Ⅲ", "Ⅳ", "Ⅴ", "Ⅵ", "Ⅶ",
    "Ⅷ", "Ⅸ", "Ⅹ", "㈠", "㈡", "㈢", "㈣", "㈤",
];

const CAT_XL: &[&str] = &[
    "α", "β", "γ", "δ", "ε", "ζ", "η", "θ", "ι", "κ", "λ", "μ", "ν", "ξ", "π", "ρ", "σ", "τ",
    "υ", "φ", "χ", "ψ", "ω", "Δ", "Ω", "Σ", "Π", "Φ", "Ψ",
];

const CAT_DW: &[&str] = &[
    "℃", "℉", "￥", "€", "£", "¢", "＄", "％", "‰", "№", "㎡", "㎥", "㎜", "㎝", "㎞", "㎏", "㎖",
];

const CAT_BQ: &[&str] = &[
    "(´▽｀)",
    "(｡･ω･｡)",
    "(๑•̀ㅂ•́)و✧",
    "ヾ(≧▽≦*)o",
    "(つ≧▽≦)つ",
    "(￣▽￣)\"",
    "(╯°□°）╯︵ ┻━┻",
    "(；´д｀)ゞ",
    "(*^▽^*)",
    "(oﾟvﾟ)ノ",
];

const QUICK_SYMBOLS: &[(&str, &str)] = &[
    ("/", "标点"),
    ("、", "顿号"),
    ("「」", "括号"),
    ("『』", "括号"),
    ("【】", "括号"),
    ("✦", "星芒"),
    ("☾", "新月"),
    ("★", "星"),
    ("→", "箭头"),
    ("✓", "勾"),
    ("✕", "叉"),
    ("℃", "单位"),
    ("∞", "数学"),
    ("♥", "心"),
    ("①", "序号"),
];

struct SymbolCategory {
    code: &'static str,
    label: &'static str,
    aliases: &'static [&'static str],
    items: &'static [&'static str],
}

const CATEGORIES: &[SymbolCategory] = &[
    SymbolCategory { code: "bd", label: "标点", aliases: &["biaodian", "bd", "punct"], items: CAT_BD },
    SymbolCategory { code: "fh", label: "符号", aliases: &["fuhao", "fh", "sym"], items: CAT_FH },
    SymbolCategory { code: "jt", label: "箭头", aliases: &["jiantou", "jt", "arrow"], items: CAT_JT },
    SymbolCategory { code: "sx", label: "数学", aliases: &["shuxue", "sx", "math"], items: CAT_SX },
    SymbolCategory { code: "xh", label: "序号", aliases: &["xuhao", "xh", "num"], items: CAT_XH },
    SymbolCategory { code: "xl", label: "希腊", aliases: &["xila", "xl", "greek"], items: CAT_XL },
    SymbolCategory { code: "dw", label: "单位", aliases: &["danwei", "dw", "unit"], items: CAT_DW },
    SymbolCategory { code: "bq", label: "颜文字", aliases: &["biaoqing", "bq", "kaomoji"], items: CAT_BQ },
];

const KEYWORD_SYMBOLS: &[(&[&str], &str, &[&str])] = &[
    (&["xin", "heart", "ai"], "心", &["♥", "♡", "❤", "❣", "❥"]),
    (&["xing", "star"], "星", &["✦", "✧", "★", "☆", "✩", "✪", "✭"]),
    (&["yue", "moon"], "月", &["☾", "☽", "◐", "◑", "○", "●"]),
    (&["gou", "check", "dui"], "勾", &["✓", "✔", "☑"]),
    (&["cha", "cross", "cuo"], "叉", &["✕", "✖", "✗", "✘", "☒"]),
    (&["quan", "circle"], "圈", &["○", "●", "◎", "◌", "①", "②", "③", "④", "⑤"]),
    (&["kuohao", "kh"], "括号", &["「」", "『』", "【】", "《》", "〖〗", "〔〕", "（）", "〈〉"]),
];

fn make_cand(raw_len: usize, text: String, comment: Option<&str>, score: i32) -> DecodedCandidate {
    DecodedCandidate {
        text,
        matched_len: raw_len,
        syllables: String::new(),
        compact_key: String::new(),
        score,
        comment: comment.map(str::to_owned),
        has_abbrev: false,
        is_typo: false,
    }
}

/// Decodes `/` inline symbol & special-font commands.
pub fn decode_slash_command(raw: &str) -> DecodeResult {
    let raw_len = raw.len();
    let rest = raw.strip_prefix('/').unwrap_or(raw);

    if rest.is_empty() {
        let candidates = QUICK_SYMBOLS
            .iter()
            .enumerate()
            .map(|(i, &(sym, label))| make_cand(raw_len, sym.to_owned(), Some(label), 10_000 - i as i32))
            .collect();
        return DecodeResult {
            candidates,
            formatted_preedit: "/ 符号 · /bd /fh /jt /sx /f花体".to_owned(),
        };
    }

    // Inline special font trigger: `/f...` or `/z...`
    let first_byte = rest.as_bytes()[0].to_ascii_lowercase();
    if first_byte == b'f' || first_byte == b'z' {
        let rest_after = &rest[1..];
        let trimmed = rest_after
            .strip_prefix('\'')
            .or_else(|| rest_after.strip_prefix(':'))
            .unwrap_or(rest_after);
        let is_fh_cat = rest.eq_ignore_ascii_case("fh") || rest.eq_ignore_ascii_case("fuhao");
        if !is_fh_cat {
            let body = trimmed.replace('_', " ");
            let sample = if body.is_empty() { "Daimon" } else { body.as_str() };
            let mut candidates: Vec<DecodedCandidate> = SpecialFontStyle::ALL
                .iter()
                .copied()
                .filter(|&st| st != SpecialFontStyle::Normal)
                .enumerate()
                .map(|(i, st)| {
                    make_cand(
                        raw_len,
                        transform_special_font(sample, st),
                        Some(st.short_comment()),
                        9_500 - i as i32,
                    )
                })
                .collect();
            if !body.is_empty() {
                candidates.push(make_cand(raw_len, format!("【{body}】"), Some("括号"), 9_000));
                candidates.push(make_cand(raw_len, format!("『{body}』"), Some("括号"), 8_999));
                candidates.push(make_cand(raw_len, format!("☾ {body} ☽"), Some("月饰"), 8_998));
            }
            let preedit = if body.is_empty() {
                "/f <输入英文或文字>".to_owned()
            } else {
                format!("/f {body}")
            };
            return DecodeResult {
                candidates,
                formatted_preedit: preedit,
            };
        }
    }

    let low = rest.to_ascii_lowercase();
    let mut candidates: Vec<DecodedCandidate> = Vec::new();
    let mut push_unique = |text: &str, label: &str, score: i32| {
        if !candidates.iter().any(|c| c.text == text) {
            candidates.push(make_cand(raw_len, text.to_owned(), Some(label), score));
        }
    };

    // Exact category / alias match first
    if let Some(cat) = CATEGORIES
        .iter()
        .find(|c| c.aliases.iter().any(|&a| a == low))
    {
        for (i, &sym) in cat.items.iter().enumerate() {
            push_unique(sym, cat.label, 9_500 - i as i32);
        }
        return DecodeResult {
            candidates,
            formatted_preedit: format!("/{low} · {}", cat.label),
        };
    }

    // Keyword symbol match
    for &(keys, label, syms) in KEYWORD_SYMBOLS {
        if keys.iter().any(|&k| k == low || (low.len() >= 2 && k.starts_with(&low))) {
            for (i, &sym) in syms.iter().enumerate() {
                push_unique(sym, label, 9_400 - i as i32);
            }
        }
    }

    // Category prefix match (e.g. `/b` previews `bd` + `bq`)
    for cat in CATEGORIES {
        if cat.code.starts_with(&low) || cat.aliases.iter().any(|&a| a.starts_with(&low)) {
            for (i, &sym) in cat.items.iter().take(6).enumerate() {
                push_unique(sym, cat.label, 8_800 - i as i32);
            }
        }
    }

    // Literal slash fallback so raw `/` strings remain committable
    drop(push_unique);
    if candidates.is_empty() {
        candidates.push(make_cand(raw_len, raw.to_owned(), Some("原样"), 8_000));
        for (i, &(sym, label)) in QUICK_SYMBOLS.iter().skip(1).take(6).enumerate() {
            if !candidates.iter().any(|c| c.text == sym) {
                candidates.push(make_cand(raw_len, sym.to_owned(), Some(label), 7_500 - i as i32));
            }
        }
    }

    DecodeResult {
        candidates,
        formatted_preedit: raw.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_font_transforms_handle_exceptions_and_cjk() {
        assert_eq!(transform_special_font("Daimon", SpecialFontStyle::Normal), "Daimon");
        assert_eq!(transform_special_font("Daimon", SpecialFontStyle::Gothic), "𝕯𝖆𝖎𝖒𝖔𝖓");
        assert_eq!(transform_special_font("Daimon", SpecialFontStyle::Script), "𝓓𝓪𝓲𝓶𝓸𝓷");
        assert_eq!(transform_special_font("CHNPQRZ", SpecialFontStyle::DoubleStruck), "ℂℍℕℙℚℝℤ");
        assert_eq!(transform_special_font("A0", SpecialFontStyle::DoubleStruck), "𝔸𝟘");
        assert_eq!(transform_special_font("Ab", SpecialFontStyle::BoldItalic), "𝑨𝒃");
        assert_eq!(transform_special_font("a1", SpecialFontStyle::Monospace), "𝚊𝟷");
        assert_eq!(transform_special_font("A01", SpecialFontStyle::Circled), "Ⓐ⓪①");
        assert_eq!(transform_special_font("Daimon", SpecialFontStyle::SmallCaps), "ᴅᴀɪᴍᴏɴ");
        assert_eq!(transform_special_font("AZ 9", SpecialFontStyle::Fullwidth), "ＡＺ\u{3000}９");
        assert_eq!(transform_special_font("你好", SpecialFontStyle::OrnamentLuna), "✦ 你好 ✦");
        // Non-ASCII passes through unchanged in alphanumeric styles
        assert_eq!(transform_special_font("你好", SpecialFontStyle::Gothic), "你好");
    }

    #[test]
    fn slash_commands_decode_categories_keywords_and_fonts() {
        let root = decode_slash_command("/");
        assert_eq!(root.candidates[0].text, "/");
        assert!(root.candidates.iter().any(|c| c.text == "✦"));

        let bd = decode_slash_command("/bd");
        assert_eq!(bd.candidates[0].text, "，");
        assert!(bd.candidates.iter().any(|c| c.text == "「」"));

        let fh = decode_slash_command("/fh");
        assert!(fh.candidates.iter().any(|c| c.text == "☾"));

        let jt = decode_slash_command("/jt");
        assert_eq!(jt.candidates[0].text, "→");

        let sx = decode_slash_command("/sx");
        assert!(sx.candidates.iter().any(|c| c.text == "∞"));

        let kw = decode_slash_command("/xing");
        assert!(kw.candidates.iter().any(|c| c.text == "★"));

        let f_empty = decode_slash_command("/f");
        assert_eq!(f_empty.candidates[0].text, "𝕯𝖆𝖎𝖒𝖔𝖓");

        let f_word = decode_slash_command("/fDaimon");
        assert_eq!(f_word.candidates[0].text, "𝕯𝖆𝖎𝖒𝖔𝖓");
        assert_eq!(f_word.candidates[1].text, "𝓓𝓪𝓲𝓶𝓸𝓷");
        assert!(f_word.candidates.iter().any(|c| c.text == "【Daimon】"));

        let b_prefix = decode_slash_command("/b");
        assert!(b_prefix.candidates.iter().any(|c| c.text == "，"));
        assert!(b_prefix.candidates.iter().any(|c| c.text == "(´▽｀)"));
    }

    #[test]
    fn special_font_style_roundtrips_and_cycles() {
        for style in SpecialFontStyle::ALL {
            assert_eq!(SpecialFontStyle::from_id(style.id()), style);
        }
        assert_eq!(SpecialFontStyle::Normal.next(), SpecialFontStyle::Gothic);
        assert_eq!(SpecialFontStyle::OrnamentLuna.next(), SpecialFontStyle::Normal);
    }
}
