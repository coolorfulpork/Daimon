// SPDX-License-Identifier: Apache-2.0
//! Pinyin input scheme definitions, valid Mandarin syllable inventory,
//! canonical syllable segmentation, and Shuangpin decoding tables
//! (Xiaohe, Ziranma, Microsoft).

/// Supported input schemes for Daimon's decoding engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PinyinScheme {
    #[default]
    FullPinyin,
    Xiaohe,
    Ziranma,
    Microsoft,
    Wubi86,
    JapaneseRomaji,
    Korean2Set,
}

impl PinyinScheme {
    /// Returns true if the scheme uses two-key Shuangpin encoding.
    pub fn is_shuangpin(self) -> bool {
        matches!(self, Self::Xiaohe | Self::Ziranma | Self::Microsoft)
    }

    /// Returns true if the scheme uses a dedicated non-pinyin decoder.
    pub fn is_alt_scheme(self) -> bool {
        matches!(
            self,
            Self::Wubi86 | Self::JapaneseRomaji | Self::Korean2Set
        )
    }

    /// Returns true if the given ASCII character can appear as a valid raw input
    /// character for this scheme (e.g. `;` for `ing` in Microsoft Shuangpin).
    pub fn accepts_preedit_char(self, ch: char, current_len: usize) -> bool {
        match self {
            Self::Wubi86 => ch.is_ascii_lowercase(),
            Self::JapaneseRomaji => ch.is_ascii_lowercase() || ch == '-' || ch == '\'',
            Self::Korean2Set => ch.is_ascii_alphabetic(),
            Self::Microsoft => {
                ch.is_ascii_lowercase() || (ch == ';' && (current_len % 2 == 1))
            }
            _ => ch.is_ascii_lowercase(),
        }
    }
}

/// Complete sorted table of standard Mandarin Pinyin syllables (using `v` for `ü`).
pub const VALID_SYLLABLES: &[&str] = &[
    "a", "ai", "an", "ang", "ao",
    "ba", "bai", "ban", "bang", "bao", "bei", "ben", "beng", "bi", "bian", "biao", "bie", "bin", "bing", "bo", "bu",
    "ca", "cai", "can", "cang", "cao", "ce", "cen", "ceng", "cha", "chai", "chan", "chang", "chao", "che", "chen", "cheng", "chi", "chong", "chou", "chu", "chua", "chuai", "chuan", "chuang", "chui", "chun", "chuo", "ci", "cong", "cou", "cu", "cuan", "cui", "cun", "cuo",
    "da", "dai", "dan", "dang", "dao", "de", "dei", "den", "deng", "di", "dia", "dian", "diao", "die", "ding", "diu", "dong", "dou", "du", "duan", "dui", "dun", "duo",
    "e", "ei", "en", "eng", "er",
    "fa", "fan", "fang", "fei", "fen", "feng", "fiao", "fo", "fou", "fu",
    "ga", "gai", "gan", "gang", "gao", "ge", "gei", "gen", "geng", "gong", "gou", "gu", "gua", "guai", "guan", "guang", "gui", "gun", "guo",
    "ha", "hai", "han", "hang", "hao", "he", "hei", "hen", "heng", "hong", "hou", "hu", "hua", "huai", "huan", "huang", "hui", "hun", "huo",
    "ji", "jia", "jian", "jiang", "jiao", "jie", "jin", "jing", "jiong", "jiu", "ju", "juan", "jue", "jun",
    "ka", "kai", "kan", "kang", "kao", "ke", "kei", "ken", "keng", "kong", "kou", "ku", "kua", "kuai", "kuan", "kuang", "kui", "kun", "kuo",
    "la", "lai", "lan", "lang", "lao", "le", "lei", "leng", "li", "lia", "lian", "liang", "liao", "lie", "lin", "ling", "liu", "lo", "long", "lou", "lu", "luan", "lun", "luo", "lv", "lve",
    "ma", "mai", "man", "mang", "mao", "me", "mei", "men", "meng", "mi", "mian", "miao", "mie", "min", "ming", "miu", "mo", "mou", "mu",
    "na", "nai", "nan", "nang", "nao", "ne", "nei", "nen", "neng", "ni", "nian", "niang", "niao", "nie", "nin", "ning", "niu", "nong", "nou", "nu", "nuan", "nun", "nuo", "nv", "nve",
    "o", "ou",
    "pa", "pai", "pan", "pang", "pao", "pei", "pen", "peng", "pi", "pian", "piao", "pie", "pin", "ping", "po", "pou", "pu",
    "qi", "qia", "qian", "qiang", "qiao", "qie", "qin", "qing", "qiong", "qiu", "qu", "quan", "que", "qun",
    "ran", "rang", "rao", "re", "ren", "reng", "ri", "rong", "rou", "ru", "rua", "ruan", "rui", "run", "ruo",
    "sa", "sai", "san", "sang", "sao", "se", "sen", "seng", "sha", "shai", "shan", "shang", "shao", "she", "shei", "shen", "sheng", "shi", "shou", "shu", "shua", "shuai", "shuan", "shuang", "shui", "shun", "shuo", "si", "song", "sou", "su", "suan", "sui", "sun", "suo",
    "ta", "tai", "tan", "tang", "tao", "te", "tei", "teng", "ti", "tian", "tiao", "tie", "ting", "tong", "tou", "tu", "tuan", "tui", "tun", "tuo",
    "wa", "wai", "wan", "wang", "wei", "wen", "weng", "wo", "wu",
    "xi", "xia", "xian", "xiang", "xiao", "xie", "xin", "xing", "xiong", "xiu", "xu", "xuan", "xue", "xun",
    "ya", "yan", "yang", "yao", "ye", "yi", "yin", "ying", "yo", "yong", "you", "yu", "yuan", "yue", "yun",
    "za", "zai", "zan", "zang", "zao", "ze", "zei", "zen", "zeng", "zha", "zhai", "zhan", "zhang", "zhao", "zhe", "zhei", "zhen", "zheng", "zhi", "zhong", "zhou", "zhu", "zhua", "zhuai", "zhuan", "zhuang", "zhui", "zhun", "zhuo", "zi", "zong", "zou", "zu", "zuan", "zui", "zun", "zuo",
];

/// Returns true if `s` is a valid standard Mandarin Pinyin syllable (lowercase, `v` for `ü`).
pub fn is_valid_syllable(s: &str) -> bool {
    VALID_SYLLABLES.binary_search(&s).is_ok()
}

/// Returns the static `&'static str` reference for a valid syllable if it exists.
pub fn lookup_valid_syllable(s: &str) -> Option<&'static str> {
    VALID_SYLLABLES
        .binary_search(&s)
        .ok()
        .map(|idx| VALID_SYLLABLES[idx])
}

/// Splits a compact lowercase ASCII pinyin string into canonical syllables using
/// dynamic programming (minimizing syllable count and preferring valid longer stems).
///
/// If a segment cannot be decomposed cleanly into valid syllables, falls back to
/// single-character tokens so abbreviation keys (e.g. `"yxlm"`) preserve all initials.
pub fn split_syllables(compact: &str) -> Vec<&str> {
    let n = compact.len();
    if n == 0 {
        return Vec::new();
    }
    if !compact.is_ascii() {
        return vec![compact];
    }

    // dp[i] = (unmatched_chars, syllable_count, preference_penalty, prev_pos)
    const INF: usize = usize::MAX / 4;
    let mut dp = vec![(INF, INF, INF, 0usize); n + 1];
    dp[0] = (0, 0, 0, 0);

    for i in 0..n {
        let (u_i, c_i, p_i, _) = dp[i];
        if u_i == INF {
            continue;
        }
        let max_len = (n - i).min(6);
        let mut found_valid = false;
        for len in (1..=max_len).rev() {
            let slice = &compact[i..i + len];
            if is_valid_syllable(slice) {
                found_valid = true;
                // Prefer longer leading syllables (e.g. "wan" + "an" over "wa" + "nan",
                // "fang" + "an" over "fan" + "gan") by weighting earlier positions slightly higher.
                let pref = p_i + (6 - len) * (n - i);
                let cand = (u_i, c_i + 1, pref, i);
                if (cand.0, cand.1, cand.2) < (dp[i + len].0, dp[i + len].1, dp[i + len].2) {
                    dp[i + len] = cand;
                }
            }
        }
        if !found_valid || dp[i + 1].0 > u_i + 1 {
            let cand = (u_i + 1, c_i + 1, p_i + 10, i);
            if (cand.0, cand.1, cand.2) < (dp[i + 1].0, dp[i + 1].1, dp[i + 1].2) {
                dp[i + 1] = cand;
            }
        }
    }

    let mut rev = Vec::new();
    let mut cur = n;
    while cur > 0 {
        let prev = dp[cur].3;
        rev.push(&compact[prev..cur]);
        cur = prev;
    }
    rev.reverse();
    rev
}

/// Returns candidate initials for a single leading Shuangpin key (used when an odd
/// trailing key is present during incremental typing).
pub fn shuangpin_initial_candidates(scheme: PinyinScheme, ch: char) -> &'static [&'static str] {
    let c = ch.to_ascii_lowercase();
    match scheme {
        PinyinScheme::FullPinyin | PinyinScheme::Wubi86 | PinyinScheme::JapaneseRomaji | PinyinScheme::Korean2Set => single_letter_slice(c),
        PinyinScheme::Xiaohe | PinyinScheme::Ziranma => match c {
            'u' => &["sh"],
            'i' => &["ch"],
            'v' => &["zh"],
            'a' => &["a"],
            'e' => &["e"],
            'o' => &["o"],
            _ => single_letter_slice(c),
        },
        PinyinScheme::Microsoft => match c {
            'u' => &["sh"],
            'i' => &["ch"],
            'v' => &["zh"],
            'o' => &["a", "e", "o"],
            _ => single_letter_slice(c),
        },
    }
}

fn single_letter_slice(c: char) -> &'static [&'static str] {
    match c {
        'a' => &["a"],
        'b' => &["b"],
        'c' => &["c"],
        'd' => &["d"],
        'e' => &["e"],
        'f' => &["f"],
        'g' => &["g"],
        'h' => &["h"],
        'i' => &["i"],
        'j' => &["j"],
        'k' => &["k"],
        'l' => &["l"],
        'm' => &["m"],
        'n' => &["n"],
        'o' => &["o"],
        'p' => &["p"],
        'q' => &["q"],
        'r' => &["r"],
        's' => &["s"],
        't' => &["t"],
        'u' => &["u"],
        'v' => &["v"],
        'w' => &["w"],
        'x' => &["x"],
        'y' => &["y"],
        'z' => &["z"],
        _ => &[],
    }
}

/// Decodes a two-key Shuangpin pair `(first, second)` into all valid Mandarin
/// Pinyin syllables defined by `scheme`.
pub fn decode_shuangpin_pair(scheme: PinyinScheme, first: char, second: char) -> Vec<&'static str> {
    let k1 = first.to_ascii_lowercase();
    let k2 = second.to_ascii_lowercase();

    match scheme {
        PinyinScheme::FullPinyin | PinyinScheme::Wubi86 | PinyinScheme::JapaneseRomaji | PinyinScheme::Korean2Set => {
            let mut buf = [0u8; 2];
            if k1.is_ascii_lowercase() && k2.is_ascii_lowercase() {
                buf[0] = k1 as u8;
                buf[1] = k2 as u8;
                if let Ok(s) = std::str::from_utf8(&buf) {
                    if let Some(valid) = lookup_valid_syllable(s) {
                        return vec![valid];
                    }
                }
            }
            Vec::new()
        }
        PinyinScheme::Xiaohe => decode_xiaohe_pair(k1, k2),
        PinyinScheme::Ziranma => decode_ziranma_pair(k1, k2),
        PinyinScheme::Microsoft => decode_microsoft_pair(k1, k2),
    }
}

/// Decodes an entire Shuangpin input string into per-syllable candidate lists.
///
/// Even pairs are decoded into complete valid syllables. If the input has an odd
/// trailing key, the final element contains initial candidates for incremental typing.
pub fn decode_shuangpin_sequence(scheme: PinyinScheme, input: &str) -> Vec<Vec<&'static str>> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::with_capacity(chars.len().div_ceil(2));
    let mut i = 0;
    while i < chars.len() {
        if i + 1 < chars.len() {
            out.push(decode_shuangpin_pair(scheme, chars[i], chars[i + 1]));
            i += 2;
        } else {
            out.push(shuangpin_initial_candidates(scheme, chars[i]).to_vec());
            i += 1;
        }
    }
    out
}

fn combine_initial_finals(initial: &str, finals: &[&str]) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut buf = String::with_capacity(8);
    for &fin in finals {
        buf.clear();
        buf.push_str(initial);
        buf.push_str(fin);
        if let Some(valid) = lookup_valid_syllable(&buf) {
            if !out.contains(&valid) {
                out.push(valid);
            }
        }
        // Standard pinyin writes `u` instead of `v` after j, q, x, y (e.g. `jue`, `ju`).
        if matches!(initial, "j" | "q" | "x" | "y") && fin.starts_with('v') {
            buf.clear();
            buf.push_str(initial);
            buf.push('u');
            buf.push_str(&fin[1..]);
            if let Some(valid) = lookup_valid_syllable(&buf) {
                if !out.contains(&valid) {
                    out.push(valid);
                }
            }
        }
    }
    out
}

fn common_shuangpin_initial(k1: char) -> Option<&'static str> {
    match k1 {
        'b' => Some("b"),
        'p' => Some("p"),
        'm' => Some("m"),
        'f' => Some("f"),
        'd' => Some("d"),
        't' => Some("t"),
        'n' => Some("n"),
        'l' => Some("l"),
        'g' => Some("g"),
        'k' => Some("k"),
        'h' => Some("h"),
        'j' => Some("j"),
        'q' => Some("q"),
        'x' => Some("x"),
        'r' => Some("r"),
        'z' => Some("z"),
        'c' => Some("c"),
        's' => Some("s"),
        'y' => Some("y"),
        'w' => Some("w"),
        'u' => Some("sh"),
        'i' => Some("ch"),
        'v' => Some("zh"),
        _ => None,
    }
}

/// Zero-initial decoding shared by Xiaohe and Ziranma:
/// - Single-letter finals are doubled (`aa`->`a`, `oo`->`o`, `ee`->`e`).
/// - Two-letter finals are typed literally (`ai`, `ei`, `ao`, `ou`, `an`, `en`, `er`).
/// - Three-letter finals use first letter + final key (`ah`->`ang`, `eg`->`eng`).
fn decode_zero_initial_xz(k1: char, k2: char) -> Option<&'static str> {
    match (k1, k2) {
        ('a', 'a') => Some("a"),
        ('a', 'i') => Some("ai"),
        ('a', 'n') => Some("an"),
        ('a', 'h') => Some("ang"),
        ('a', 'o') => Some("ao"),
        ('e', 'e') => Some("e"),
        ('e', 'i') => Some("ei"),
        ('e', 'n') => Some("en"),
        ('e', 'g') => Some("eng"),
        ('e', 'r') => Some("er"),
        ('o', 'o') => Some("o"),
        ('o', 'u') => Some("ou"),
        _ => None,
    }
}

fn decode_xiaohe_pair(k1: char, k2: char) -> Vec<&'static str> {
    if let Some(zero) = decode_zero_initial_xz(k1, k2) {
        return vec![zero];
    }
    let Some(initial) = common_shuangpin_initial(k1) else {
        return Vec::new();
    };
    let finals: &[&str] = match k2 {
        'q' => &["iu"],
        'w' => &["ei"],
        'e' => &["e"],
        'r' => &["uan", "er"],
        't' => &["ue", "ve"],
        'y' => &["un"],
        'u' => &["u"],
        'i' => &["i"],
        'o' => &["o", "uo"],
        'p' => &["ie"],
        'a' => &["a"],
        's' => &["ong", "iong"],
        'd' => &["ai"],
        'f' => &["en"],
        'g' => &["eng"],
        'h' => &["ang"],
        'j' => &["an"],
        'k' => &["ing", "uai"],
        'l' => &["iang", "uang"],
        'z' => &["ou"],
        'x' => &["ia", "ua"],
        'c' => &["ao"],
        'v' => &["ui", "v"],
        'b' => &["in"],
        'n' => &["iao"],
        'm' => &["ian"],
        _ => &[],
    };
    combine_initial_finals(initial, finals)
}

fn decode_ziranma_pair(k1: char, k2: char) -> Vec<&'static str> {
    if let Some(zero) = decode_zero_initial_xz(k1, k2) {
        return vec![zero];
    }
    let Some(initial) = common_shuangpin_initial(k1) else {
        return Vec::new();
    };
    let finals: &[&str] = match k2 {
        'q' => &["iu"],
        'w' => &["ia", "ua"],
        'e' => &["e"],
        'r' => &["uan", "er"],
        't' => &["ue", "ve"],
        'y' => &["uai", "ing"],
        'u' => &["u"],
        'i' => &["i"],
        'o' => &["o", "uo"],
        'p' => &["un"],
        'a' => &["a"],
        's' => &["ong", "iong"],
        'd' => &["iang", "uang"],
        'f' => &["en"],
        'g' => &["eng"],
        'h' => &["ang"],
        'j' => &["an"],
        'k' => &["ao"],
        'l' => &["ai"],
        'z' => &["ei"],
        'x' => &["ie"],
        'c' => &["iao"],
        'v' => &["ui", "v"],
        'b' => &["ou"],
        'n' => &["in"],
        'm' => &["ian"],
        _ => &[],
    };
    combine_initial_finals(initial, finals)
}

fn decode_microsoft_pair(k1: char, k2: char) -> Vec<&'static str> {
    // Zero-initial syllables start with 'o' in Microsoft Shuangpin.
    if k1 == 'o' {
        let zero = match k2 {
            'a' => Some("a"),
            'o' => Some("o"),
            'e' => Some("e"),
            'l' => Some("ai"),
            'z' => Some("ei"),
            'k' => Some("ao"),
            'b' => Some("ou"),
            'j' => Some("an"),
            'f' => Some("en"),
            'h' => Some("ang"),
            'g' => Some("eng"),
            'r' => Some("er"),
            _ => None,
        };
        return zero.into_iter().collect();
    }

    let Some(initial) = common_shuangpin_initial(k1) else {
        return Vec::new();
    };
    let finals: &[&str] = match k2 {
        'q' => &["iu"],
        'w' => &["ia", "ua"],
        'e' => &["e"],
        'r' => &["uan", "er"],
        't' => &["ue", "ve"],
        'y' => &["uai", "v"],
        'u' => &["u"],
        'i' => &["i"],
        'o' => &["o", "uo"],
        'p' => &["un"],
        'a' => &["a"],
        's' => &["ong", "iong"],
        'd' => &["iang", "uang"],
        'f' => &["en"],
        'g' => &["eng"],
        'h' => &["ang"],
        'j' => &["an"],
        'k' => &["ao"],
        'l' => &["ai"],
        ';' => &["ing"],
        'z' => &["ei"],
        'x' => &["ie"],
        'c' => &["iao"],
        'v' => &["ui", "ve"],
        'b' => &["ou"],
        'n' => &["in"],
        'm' => &["ian"],
        _ => &[],
    };
    combine_initial_finals(initial, finals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_syllables_table_is_strictly_sorted() {
        for pair in VALID_SYLLABLES.windows(2) {
            assert!(
                pair[0] < pair[1],
                "VALID_SYLLABLES not strictly sorted: {} >= {}",
                pair[0],
                pair[1]
            );
        }
        assert!(is_valid_syllable("zhong"));
        assert!(is_valid_syllable("shuang"));
        assert!(is_valid_syllable("lv"));
        assert!(is_valid_syllable("er"));
        assert!(!is_valid_syllable("zhon"));
        assert!(!is_valid_syllable("gno"));
    }

    #[test]
    fn split_syllables_handles_phrases_and_abbreviations() {
        assert_eq!(split_syllables("nihao"), vec!["ni", "hao"]);
        assert_eq!(split_syllables("zhongwen"), vec!["zhong", "wen"]);
        assert_eq!(
            split_syllables("yingxionglianmeng"),
            vec!["ying", "xiong", "lian", "meng"]
        );
        assert_eq!(split_syllables("jiuzhidao"), vec!["jiu", "zhi", "dao"]);
        assert_eq!(split_syllables("fangan"), vec!["fang", "an"]);
        assert_eq!(split_syllables("wanan"), vec!["wan", "an"]);
        assert_eq!(split_syllables("yxlm"), vec!["y", "x", "l", "m"]);
    }

    #[test]
    fn xiaohe_shuangpin_decodes_standard_pairs_and_zero_initials() {
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Xiaohe, "nihc"),
            vec![vec!["ni"], vec!["hao"]]
        );
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Xiaohe, "vswf"),
            vec![vec!["zhong"], vec!["wen"]]
        );
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Xiaohe, "ulpb"),
            vec![vec!["shuang"], vec!["pin"]]
        );
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Xiaohe, "xnhe"),
            vec![vec!["xiao"], vec!["he"]]
        );
        // Zero-initial cases
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Xiaohe, 'a', 'a'),
            vec!["a"]
        );
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Xiaohe, 'a', 'h'),
            vec!["ang"]
        );
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Xiaohe, 'e', 'r'),
            vec!["er"]
        );
        // Disambiguation of dual finals: jx -> jia, hx -> hua
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Xiaohe, 'j', 'x'),
            vec!["jia"]
        );
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Xiaohe, 'h', 'x'),
            vec!["hua"]
        );
    }

    #[test]
    fn ziranma_shuangpin_decodes_standard_pairs_and_zero_initials() {
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Ziranma, "nihk"),
            vec![vec!["ni"], vec!["hao"]]
        );
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Ziranma, "vswf"),
            vec![vec!["zhong"], vec!["wen"]]
        );
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Ziranma, "udpn"),
            vec![vec!["shuang"], vec!["pin"]]
        );
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Ziranma, "zirjma"),
            vec![vec!["zi"], vec!["ran"], vec!["ma"]]
        );
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Ziranma, 'e', 'g'),
            vec!["eng"]
        );
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Ziranma, 'l', 'v'),
            vec!["lv"]
        );
    }

    #[test]
    fn microsoft_shuangpin_decodes_semicolon_ing_and_o_zero_initials() {
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Microsoft, "nihk"),
            vec![vec!["ni"], vec!["hao"]]
        );
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Microsoft, "p;mu"),
            vec![vec!["ping"], vec!["mu"]]
        );
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Microsoft, "wzrr"),
            vec![vec!["wei"], vec!["ruan"]]
        );
        assert_eq!(
            decode_shuangpin_sequence(PinyinScheme::Microsoft, "lyyb"),
            vec![vec!["lv"], vec!["you"]]
        );
        // Zero-initial 'o' prefix
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Microsoft, 'o', 'j'),
            vec!["an"]
        );
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Microsoft, 'o', 'h'),
            vec!["ang"]
        );
        assert_eq!(
            decode_shuangpin_pair(PinyinScheme::Microsoft, 'o', 'r'),
            vec!["er"]
        );
    }
}
