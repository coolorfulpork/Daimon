// SPDX-License-Identifier: Apache-2.0
//! Pure-Rust alternative input scheme decoders for Daimon IME:
//! - Wubi 86 (`PinyinScheme::Wubi86`): 25 standard 1st-level codes, compact
//!   high-frequency GB2312 single-char & phrase table, prefix lookup, `z` wildcard,
//!   and optional user-supplied `<data_dir>/wubi86.txt` (`code<TAB>word`).
//! - Japanese Romaji (`PinyinScheme::JapaneseRomaji`): deterministic Hepburn/Kunrei
//!   converter to Hiragana & Katakana plus common Romaji → Kanji entries.
//! - Korean 2-Set (`PinyinScheme::Korean2Set`): exact Hangul Jamo syllable composition
//!   with Shift tense jamo, compound vowels/codas, and vowel re-syllabification.

use crate::decoder::{DecodeResult, DecodedCandidate};
use crate::scheme::PinyinScheme;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

static CUSTOM_WUBI_TABLE: OnceLock<RwLock<Vec<(String, String)>>> = OnceLock::new();

fn custom_wubi_store() -> &'static RwLock<Vec<(String, String)>> {
    CUSTOM_WUBI_TABLE.get_or_init(|| RwLock::new(Vec::new()))
}

/// Loads an optional user-supplied Wubi 86 table (`code<TAB>word` or `word<TAB>code`
/// lines) from `<data_dir>/wubi86.txt` if present. Safe to call multiple times.
pub fn load_optional_wubi_table(data_dir: &Path) {
    let path = data_dir.join("wubi86.txt");
    let Ok(content) = std::fs::read_to_string(&path) else {
        return;
    };
    let mut rows: Vec<(String, String)> = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((a, b)) = trimmed.split_once('\t') else {
            continue;
        };
        let a = a.trim();
        let b = b.trim();
        if a.is_empty() || b.is_empty() {
            continue;
        }
        let (code, word) = if a.bytes().all(|c| c.is_ascii_lowercase()) && a.len() <= 4 {
            (a.to_ascii_lowercase(), b.to_owned())
        } else if b.bytes().all(|c| c.is_ascii_lowercase()) && b.len() <= 4 {
            (b.to_ascii_lowercase(), a.to_owned())
        } else {
            continue;
        };
        rows.push((code, word));
    }
    rows.sort_by(|x, y| x.0.cmp(&y.0));
    if let Ok(mut guard) = custom_wubi_store().write() {
        *guard = rows;
    }
}

/// Dispatches decoding for non-pinyin schemes (`Wubi86`, `JapaneseRomaji`, `Korean2Set`).
pub fn decode_alt_scheme(
    raw_trimmed: &str,
    scheme: PinyinScheme,
    max_candidates: usize,
) -> DecodeResult {
    match scheme {
        PinyinScheme::Wubi86 => decode_wubi86(raw_trimmed, max_candidates),
        PinyinScheme::JapaneseRomaji => decode_japanese(raw_trimmed, max_candidates),
        PinyinScheme::Korean2Set => decode_korean(raw_trimmed, max_candidates),
        _ => DecodeResult {
            candidates: Vec::new(),
            formatted_preedit: raw_trimmed.to_owned(),
        },
    }
}

// =============================================================================
// 1. Wubi 86
// =============================================================================

/// Standard Wubi 86 1st-level codes + compact high-frequency GB2312 table.
const WUBI86_TABLE: &[(&str, &str)] = &[
    // 25 standard 1st-level single-key codes
    ("a", "工"),
    ("b", "了"),
    ("c", "以"),
    ("d", "在"),
    ("e", "有"),
    ("f", "地"),
    ("g", "一"),
    ("h", "上"),
    ("i", "不"),
    ("j", "是"),
    ("k", "中"),
    ("l", "国"),
    ("m", "同"),
    ("n", "民"),
    ("o", "为"),
    ("p", "这"),
    ("q", "我"),
    ("r", "的"),
    ("s", "要"),
    ("t", "和"),
    ("u", "产"),
    ("v", "发"),
    ("w", "人"),
    ("x", "经"),
    ("y", "主"),
    // High-frequency 2–4 key single characters
    ("aa", "式"),
    ("aaaa", "工"),
    ("ad", "工"),
    ("ag", "七"),
    ("an", "或"),
    ("ao", "其"),
    ("aq", "区"),
    ("as", "共"),
    ("aw", "某"),
    ("ba", "忍"),
    ("bc", "勇"),
    ("bd", "子"),
    ("bg", "卫"),
    ("bh", "子"),
    ("bi", "也"),
    ("bl", "书"),
    ("bm", "又"),
    ("bn", "也"),
    ("bnh", "也"),
    ("bnn", "书"),
    ("bq", "飞"),
    ("br", "卫"),
    ("bt", "也"),
    ("bv", "承"),
    ("bx", "子"),
    ("by", "习"),
    ("ca", "对"),
    ("cb", "通"),
    ("cc", "能"),
    ("ce", "对"),
    ("cf", "对"),
    ("cfy", "对"),
    ("cg", "马"),
    ("ci", "难"),
    ("cj", "预"),
    ("ck", "台"),
    ("cl", "双"),
    ("cn", "观"),
    ("cny", "戏"),
    ("cq", "欢"),
    ("cr", "发"),
    ("cs", "参"),
    ("ct", "劝"),
    ("cu", "双"),
    ("cv", "又"),
    ("cw", "鸡"),
    ("cx", "能"),
    ("cy", "双"),
    ("da", "大"),
    ("dc", "右"),
    ("dd", "大"),
    ("dddd", "大"),
    ("df", "古"),
    ("dg", "石"),
    ("dh", "在"),
    ("dhf", "在"),
    ("di", "有"),
    ("dk", "有"),
    ("dl", "压"),
    ("dm", "左"),
    ("dn", "有"),
    ("do", "有"),
    ("dp", "布"),
    ("dq", "面"),
    ("dr", "有"),
    ("ds", "页"),
    ("dt", "万"),
    ("du", "百"),
    ("dv", "有"),
    ("dw", "有"),
    ("dx", "存"),
    ("dy", "厂"),
    ("ea", "用"),
    ("eb", "服"),
    ("ec", "鹏"),
    ("ed", "有"),
    ("ee", "月"),
    ("eeee", "月"),
    ("ef", "月"),
    ("eg", "且"),
    ("eh", "且"),
    ("ei", "周"),
    ("ej", "风"),
    ("ek", "几"),
    ("el", "用"),
    ("em", "同"),
    ("en", "用"),
    ("eo", "胜"),
    ("ep", "肺"),
    ("eq", "多"),
    ("er", "多"),
    ("et", "且"),
    ("eu", "朋"),
    ("ev", "胀"),
    ("ew", "脚"),
    ("ex", "胎"),
    ("ey", "腕"),
    ("fa", "土"),
    ("fb", "却"),
    ("fc", "去"),
    ("fd", "去"),
    ("fe", "才"),
    ("ff", "圭"),
    ("ffff", "土"),
    ("fg", "干"),
    ("fh", "上"),
    ("fi", "未"),
    ("fj", "者"),
    ("fk", "十"),
    ("fl", "城"),
    ("fm", "士"),
    ("fn", "志"),
    ("fp", "卖"),
    ("fq", "声"),
    ("fr", "老"),
    ("ft", "地"),
    ("fu", "者"),
    ("fv", "封"),
    ("fw", "支"),
    ("fx", "协"),
    ("fy", "南"),
    ("ga", "五"),
    ("gb", "下"),
    ("gc", "天"),
    ("gd", "天"),
    ("ge", "青"),
    ("gf", "王"),
    ("gg", "五"),
    ("gggg", "王"),
    ("gh", "下"),
    ("gi", "不"),
    ("gj", "现"),
    ("gk", "下"),
    ("gl", "玩"),
    ("gm", "再"),
    ("gn", "表"),
    ("go", "更"),
    ("gp", "两"),
    ("gq", "玩"),
    ("gr", "班"),
    ("gs", "末"),
    ("gt", "与"),
    ("gu", "开"),
    ("gv", "正"),
    ("gw", "天"),
    ("gx", "政"),
    ("gy", "事"),
    ("ha", "上"),
    ("hb", "了"),
    ("hc", "卡"),
    ("hd", "旧"),
    ("he", "目"),
    ("hf", "止"),
    ("hg", "上"),
    ("hh", "止"),
    ("hhhh", "目"),
    ("hi", "小"),
    ("hj", "师"),
    ("hk", "占"),
    ("hl", "卤"),
    ("hm", "具"),
    ("hn", "旧"),
    ("ho", "业"),
    ("hp", "点"),
    ("hq", "步"),
    ("hr", "临"),
    ("ht", "卡"),
    ("hu", "光"),
    ("hv", "当"),
    ("hw", "战"),
    ("hx", "卡"),
    ("hy", "尘"),
    ("ia", "水"),
    ("ib", "波"),
    ("ic", "汉"),
    ("id", "泪"),
    ("ie", "油"),
    ("if", "法"),
    ("ig", "江"),
    ("ih", "汗"),
    ("ii", "水"),
    ("iiii", "水"),
    ("ij", "温"),
    ("ik", "沾"),
    ("il", "活"),
    ("im", "治"),
    ("in", "海"),
    ("io", "洪"),
    ("ip", "深"),
    ("iq", "没"),
    ("ir", "派"),
    ("is", "漂"),
    ("it", "清"),
    ("iu", "注"),
    ("iv", "沙"),
    ("iw", "浅"),
    ("ix", "洋"),
    ("iy", "流"),
    ("ja", "日"),
    ("jb", "是"),
    ("jc", "早"),
    ("jd", "明"),
    ("je", "明"),
    ("jf", "时"),
    ("jg", "是"),
    ("jh", "日"),
    ("ji", "景"),
    ("jj", "昌"),
    ("jjjj", "日"),
    ("jk", "量"),
    ("jl", "星"),
    ("jm", "冒"),
    ("jn", "电"),
    ("jo", "最"),
    ("jp", "暖"),
    ("jq", "晚"),
    ("jr", "昨"),
    ("js", "暗"),
    ("jt", "晴"),
    ("ju", "暑"),
    ("jv", "晓"),
    ("jw", "智"),
    ("jx", "易"),
    ("jy", "映"),
    ("ka", "口"),
    ("kb", "兄"),
    ("kc", "只"),
    ("kd", "叫"),
    ("ke", "吃"),
    ("kf", "右"),
    ("kg", "中"),
    ("kh", "中"),
    ("khh", "中"),
    ("ki", "吗"),
    ("kj", "哪"),
    ("kk", "吕"),
    ("kkkk", "口"),
    ("kl", "别"),
    ("km", "号"),
    ("kn", "只"),
    ("ko", "听"),
    ("kp", "吧"),
    ("kq", "呢"),
    ("kr", "啊"),
    ("ks", "嘛"),
    ("kt", "和"),
    ("ku", "呼"),
    ("kv", "吸"),
    ("kw", "味"),
    ("kx", "鸣"),
    ("ky", "员"),
    ("la", "国"),
    ("lb", "回"),
    ("lc", "团"),
    ("ld", "因"),
    ("le", "园"),
    ("lf", "围"),
    ("lg", "国"),
    ("lgy", "国"),
    ("lh", "四"),
    ("li", "图"),
    ("lj", "固"),
    ("lk", "困"),
    ("ll", "田"),
    ("llll", "田"),
    ("lm", "圈"),
    ("ln", "圆"),
    ("lo", "团"),
    ("lp", "思"),
    ("lq", "男"),
    ("lr", "累"),
    ("ls", "界"),
    ("lt", "果"),
    ("lu", "里"),
    ("lv", "电"),
    ("lw", "黑"),
    ("lx", "墨"),
    ("ly", "甲"),
    ("ma", "同"),
    ("mb", "内"),
    ("mc", "网"),
    ("md", "山"),
    ("me", "岗"),
    ("mf", "岸"),
    ("mg", "同"),
    ("mh", "周"),
    ("mi", "风"),
    ("mj", "岁"),
    ("mk", "岩"),
    ("ml", "岛"),
    ("mm", "山"),
    ("mmmm", "山"),
    ("mn", "几"),
    ("mo", "肉"),
    ("mp", "骨"),
    ("mq", "贝"),
    ("mr", "财"),
    ("ms", "账"),
    ("mt", "购"),
    ("mu", "贴"),
    ("mv", "贩"),
    ("mw", "败"),
    ("mx", "货"),
    ("my", "贯"),
    ("na", "民"),
    ("nb", "已"),
    ("nc", "改"),
    ("nd", "局"),
    ("ne", "展"),
    ("nf", "屋"),
    ("ng", "层"),
    ("nh", "居"),
    ("ni", "屈"),
    ("nj", "屏"),
    ("nk", "尺"),
    ("nl", "尽"),
    ("nm", "尾"),
    ("nn", "已"),
    ("nnnn", "已"),
    ("no", "眉"),
    ("np", "羽"),
    ("nq", "翼"),
    ("nr", "那"),
    ("ns", "队"),
    ("nt", "防"),
    ("nu", "阳"),
    ("nv", "阴"),
    ("nw", "阿"),
    ("nx", "附"),
    ("ny", "际"),
    ("oa", "火"),
    ("ob", "为"),
    ("oc", "灯"),
    ("od", "灰"),
    ("oe", "灵"),
    ("of", "炎"),
    ("og", "灭"),
    ("oh", "烧"),
    ("oi", "烤"),
    ("oj", "照"),
    ("ok", "烦"),
    ("ol", "烂"),
    ("om", "煤"),
    ("on", "炼"),
    ("oo", "火"),
    ("oooo", "火"),
    ("op", "燃"),
    ("oq", "爆"),
    ("or", "炉"),
    ("os", "炸"),
    ("ot", "点"),
    ("ou", "热"),
    ("ov", "烟"),
    ("ow", "煌"),
    ("ox", "烂"),
    ("oy", "灿"),
    ("pa", "这"),
    ("pb", "定"),
    ("pc", "宝"),
    ("pd", "家"),
    ("pe", "它"),
    ("pf", "字"),
    ("pg", "守"),
    ("ph", "安"),
    ("pi", "完"),
    ("pj", "宏"),
    ("pk", "实"),
    ("pl", "客"),
    ("pm", "室"),
    ("pn", "写"),
    ("po", "军"),
    ("pp", "之"),
    ("pppp", "之"),
    ("pq", "宜"),
    ("pr", "官"),
    ("ps", "宗"),
    ("pt", "审"),
    ("pu", "容"),
    ("pv", "寄"),
    ("pw", "富"),
    ("px", "察"),
    ("py", "密"),
    ("qa", "我"),
    ("qb", "然"),
    ("qc", "多"),
    ("qd", "外"),
    ("qe", "久"),
    ("qf", "乐"),
    ("qg", "条"),
    ("qh", "角"),
    ("qi", "解"),
    ("qj", "色"),
    ("qk", "名"),
    ("ql", "各"),
    ("qm", "免"),
    ("qn", "急"),
    ("qo", "危"),
    ("qp", "留"),
    ("qq", "金"),
    ("qqqq", "金"),
    ("qr", "迎"),
    ("qs", "贸"),
    ("qt", "争"),
    ("qu", "鱼"),
    ("qv", "象"),
    ("qw", "狗"),
    ("qx", "狼"),
    ("qy", "狐"),
    ("ra", "的"),
    ("rb", "手"),
    ("rc", "看"),
    ("rd", "打"),
    ("re", "找"),
    ("rf", "把"),
    ("rg", "提"),
    ("rh", "接"),
    ("ri", "换"),
    ("rj", "按"),
    ("rk", "排"),
    ("rl", "控"),
    ("rm", "推"),
    ("rn", "扫"),
    ("ro", "托"),
    ("rp", "报"),
    ("rq", "指"),
    ("rr", "白"),
    ("rrrr", "白"),
    ("rs", "折"),
    ("rt", "抓"),
    ("ru", "护"),
    ("rv", "拉"),
    ("rw", "抗"),
    ("rx", "拼"),
    ("ry", "持"),
    ("sa", "木"),
    ("sb", "本"),
    ("sc", "机"),
    ("sd", "权"),
    ("se", "村"),
    ("sf", "材"),
    ("sg", "李"),
    ("sh", "杨"),
    ("si", "松"),
    ("sj", "板"),
    ("sk", "极"),
    ("sl", "林"),
    ("sm", "构"),
    ("sn", "枪"),
    ("so", "样"),
    ("sp", "根"),
    ("sq", "格"),
    ("sr", "标"),
    ("ss", "木"),
    ("ssss", "木"),
    ("st", "校"),
    ("su", "树"),
    ("sv", "核"),
    ("sw", "检"),
    ("sx", "桌"),
    ("sy", "桥"),
    ("ta", "和"),
    ("tb", "利"),
    ("tc", "种"),
    ("td", "科"),
    ("te", "移"),
    ("tf", "程"),
    ("tg", "稳"),
    ("th", "租"),
    ("ti", "积"),
    ("tj", "称"),
    ("tk", "秋"),
    ("tl", "秒"),
    ("tm", "秘"),
    ("tn", "稀"),
    ("to", "秀"),
    ("tp", "税"),
    ("tq", "稿"),
    ("tr", "稻"),
    ("ts", "私"),
    ("tt", "竹"),
    ("tttt", "禾"),
    ("tu", "等"),
    ("tv", "第"),
    ("tw", "签"),
    ("tx", "算"),
    ("ty", "管"),
    ("ua", "立"),
    ("ub", "亲"),
    ("uc", "新"),
    ("ud", "意"),
    ("ue", "章"),
    ("uf", "音"),
    ("ug", "童"),
    ("uh", "端"),
    ("ui", "站"),
    ("uj", "竞"),
    ("uk", "产"),
    ("ul", "部"),
    ("um", "商"),
    ("un", "帝"),
    ("uo", "旁"),
    ("up", "病"),
    ("uq", "痛"),
    ("ur", "症"),
    ("us", "疲"),
    ("ut", "产"),
    ("uu", "立"),
    ("uuuu", "立"),
    ("uv", "精"),
    ("uw", "数"),
    ("ux", "类"),
    ("uy", "前"),
    ("va", "女"),
    ("vb", "好"),
    ("vc", "她"),
    ("vd", "如"),
    ("ve", "妈"),
    ("vf", "姐"),
    ("vg", "妹"),
    ("vh", "始"),
    ("vi", "姓"),
    ("vj", "婚"),
    ("vk", "发"),
    ("vl", "录"),
    ("vm", "寻"),
    ("vn", "灵"),
    ("vo", "妇"),
    ("vp", "娃"),
    ("vq", "奶"),
    ("vr", "娘"),
    ("vs", "威"),
    ("vt", "委"),
    ("vu", "姿"),
    ("vv", "女"),
    ("vvvv", "女"),
    ("vw", "妖"),
    ("vx", "妙"),
    ("vy", "娱"),
    ("wa", "人"),
    ("wb", "你"),
    ("wc", "他"),
    ("wd", "们"),
    ("we", "会"),
    ("wf", "全"),
    ("wg", "合"),
    ("wh", "企"),
    ("wi", "今"),
    ("wj", "介"),
    ("wk", "从"),
    ("wl", "令"),
    ("wm", "以"),
    ("wn", "化"),
    ("wo", "代"),
    ("wp", "信"),
    ("wq", "你"),
    ("wqi", "你"),
    ("wr", "作"),
    ("ws", "保"),
    ("wt", "使"),
    ("wu", "位"),
    ("wv", "住"),
    ("ww", "从"),
    ("wwww", "人"),
    ("wx", "便"),
    ("wy", "停"),
    ("xa", "经"),
    ("xb", "线"),
    ("xc", "给"),
    ("xd", "级"),
    ("xe", "结"),
    ("xf", "绕"),
    ("xg", "组"),
    ("xh", "终"),
    ("xi", "细"),
    ("xj", "织"),
    ("xk", "绑"),
    ("xl", "统"),
    ("xm", "续"),
    ("xn", "练"),
    ("xo", "绩"),
    ("xp", "维"),
    ("xq", "约"),
    ("xr", "纯"),
    ("xs", "红"),
    ("xt", "纳"),
    ("xu", "纹"),
    ("xv", "纷"),
    ("xw", "绝"),
    ("xx", "丝"),
    ("xxxx", "丝"),
    ("xy", "绿"),
    ("ya", "主"),
    ("yb", "言"),
    ("yc", "说"),
    ("yd", "话"),
    ("ye", "请"),
    ("yf", "让"),
    ("yg", "计"),
    ("yh", "认"),
    ("yi", "识"),
    ("yj", "记"),
    ("yk", "讲"),
    ("yl", "许"),
    ("ym", "论"),
    ("yn", "设"),
    ("yo", "访"),
    ("yp", "证"),
    ("yq", "评"),
    ("yr", "该"),
    ("ys", "调"),
    ("yt", "读"),
    ("yu", "谈"),
    ("yv", "误"),
    ("yw", "课"),
    ("yx", "语"),
    ("yy", "言"),
    ("yyyy", "言"),
    // Common 2-char Wubi 86 words
    ("wqvb", "你好"),
    ("khlb", "中国"),
    ("trvb", "我们"),
    ("trwu", "他们"),
    ("wugl", "人类"),
    ("lpna", "输入"),
    ("lpif", "输入法"),
    ("jjyy", "系统"),
    ("wykb", "世界"),
    ("txwq", "科学"),
    ("fqyy", "时间"),
    ("gwyb", "工作"),
    ("wfyj", "今天"),
    ("yujj", "明天"),
    ("dwyi", "感谢"),
    ("ywyj", "语言"),
    ("yftg", "问题"),
    ("kujp", "开始"),
    ("pfdy", "完成"),
    ("pfad", "完美"),
    ("lwyb", "电脑"),
    ("lswu", "电脑"),
    ("ipyi", "游戏"),
    ("yixj", "设置"),
    ("jtyi", "显示"),
    ("jgjy", "现实"),
    ("xuyj", "翻译"),
    ("ygyg", "皮肤"),
    ("rgyi", "控制"),
];

fn decode_wubi86(raw: &str, max_candidates: usize) -> DecodeResult {
    let code = raw.to_ascii_lowercase();
    let mut exact: Vec<DecodedCandidate> = Vec::new();
    let mut prefix: Vec<DecodedCandidate> = Vec::new();
    let has_wildcard = code.contains('z');

    let matches_wildcard = |entry_code: &str, pat: &str| -> bool {
        if entry_code.len() != pat.len() {
            return false;
        }
        entry_code
            .bytes()
            .zip(pat.bytes())
            .all(|(ec, pc)| pc == b'z' || ec == pc)
    };

    let push_item = |code_s: &str, word: &str, is_exact: bool, score: i32, exact: &mut Vec<DecodedCandidate>, prefix: &mut Vec<DecodedCandidate>| {
        let cand = DecodedCandidate {
            text: word.to_owned(),
            matched_len: raw.len(),
            syllables: code_s.to_owned(),
            compact_key: code_s.to_owned(),
            score,
            comment: if is_exact { None } else { Some(code_s.to_owned()) },
            has_abbrev: !is_exact,
            is_typo: has_wildcard,
        };
        if is_exact {
            if !exact.iter().any(|c| c.text == cand.text) {
                exact.push(cand);
            }
        } else if !prefix.iter().any(|c| c.text == cand.text) && !exact.iter().any(|c| c.text == cand.text) {
            prefix.push(cand);
        }
    };

    // Optional user-loaded external Wubi table first (higher priority).
    if let Ok(guard) = custom_wubi_store().read() {
        for (ec, word) in guard.iter() {
            if has_wildcard {
                if matches_wildcard(ec, &code) {
                    push_item(ec, word, true, 9000, &mut exact, &mut prefix);
                }
            } else if ec == &code {
                push_item(ec, word, true, 9500, &mut exact, &mut prefix);
            } else if ec.starts_with(&code) && prefix.len() < 48 {
                let s = 4000 - (ec.len() as i32 * 100);
                push_item(ec, word, false, s, &mut exact, &mut prefix);
            }
        }
    }

    for (idx, (ec, word)) in WUBI86_TABLE.iter().enumerate() {
        if has_wildcard {
            if matches_wildcard(ec, &code) {
                push_item(ec, word, true, 8500 - idx as i32, &mut exact, &mut prefix);
            }
        } else if *ec == code {
            push_item(ec, word, true, 9000 - idx as i32, &mut exact, &mut prefix);
        } else if ec.starts_with(&code) && prefix.len() < 48 {
            let s = 3500 - (ec.len() as i32 * 100) - idx as i32;
            push_item(ec, word, false, s, &mut exact, &mut prefix);
        }
    }

    exact.extend(prefix);
    exact.truncate(max_candidates.max(1).max(63));
    DecodeResult {
        candidates: exact,
        formatted_preedit: code,
    }
}

// =============================================================================
// 2. Japanese Romaji -> Hiragana / Katakana / Common Kanji
// =============================================================================

const JP_KANJI_TABLE: &[(&str, &str)] = &[
    ("nihon", "日本"),
    ("nippon", "日本"),
    ("nihongo", "日本語"),
    ("tokyo", "東京"),
    ("toukyou", "東京"),
    ("osaka", "大阪"),
    ("kyoto", "京都"),
    ("arigatou", "有難う"),
    ("arigato", "有難う"),
    ("konnichiwa", "こんにちは"),
    ("konbanwa", "こんばんは"),
    ("ohayou", "おはよう"),
    ("sayounara", "さようなら"),
    ("sumimasen", "すみません"),
    ("watashi", "私"),
    ("boku", "僕"),
    ("anata", "貴方"),
    ("sensei", "先生"),
    ("gakusei", "学生"),
    ("tomodachi", "友達"),
    ("kazoku", "家族"),
    ("sekai", "世界"),
    ("kokoro", "心"),
    ("ai", "愛"),
    ("yume", "夢"),
    ("sora", "空"),
    ("tsuki", "月"),
    ("hikari", "光"),
    ("kage", "影"),
    ("hana", "花"),
    ("yama", "山"),
    ("kawa", "川"),
    ("umi", "海"),
    ("kaze", "風"),
    ("ame", "雨"),
    ("yuki", "雪"),
    ("hi", "日"),
    ("mizu", "水"),
    ("tetsu", "鉄"),
    ("kami", "神"),
    ("oni", "鬼"),
    ("daimon", "大門"),
    ("kawaii", "可愛い"),
    ("sugoi", "凄い"),
    ("oishii", "美味しい"),
    ("tanoshii", "楽しい"),
    ("ureshii", "嬉しい"),
    ("hayai", "早い"),
    ("takarai", "宝"),
    ("taberu", "食べる"),
    ("nomu", "飲む"),
    ("iku", "行く"),
    ("kuru", "来る"),
    ("miru", "見る"),
    ("kiku", "聞く"),
    ("hanasu", "話す"),
    ("kaku", "書く"),
    ("yomu", "読む"),
    ("shinu", "死ぬ"),
    ("ikiru", "生きる"),
    ("geemu", "ゲーム"),
    ("pasokon", "パソコン"),
    ("nyuuryoku", "入力"),
    ("henkan", "変換"),
    ("kanji", "漢字"),
    ("hiragana", "平仮名"),
    ("katakana", "片仮名"),
    ("daisuki", "大好き"),
    ("ganbatte", "頑張って"),
    ("yoroshiku", "よろしく"),
    ("hai", "はい"),
    ("iie", "いいえ"),
    ("kyou", "今日"),
    ("ashita", "明日"),
    ("kinou", "昨日"),
    ("ima", "今"),
    ("jikan", "時間"),
    ("denwa", "電話"),
    ("shigoto", "仕事"),
    ("gakkou", "学校"),
    ("kaisha", "会社"),
    ("kuruma", "車"),
    ("densha", "電車"),
    ("heya", "部屋"),
    ("ie", "家"),
    ("neko", "猫"),
    ("inu", "犬"),
    ("tori", "鳥"),
    ("sakura", "桜"),
];

const ROMAJI_3: &[(&str, &str)] = &[
    ("kya", "きゃ"), ("kyu", "きゅ"), ("kyo", "きょ"),
    ("sha", "しゃ"), ("shu", "しゅ"), ("sho", "しょ"),
    ("cha", "ちゃ"), ("chu", "ちゅ"), ("cho", "ちょ"),
    ("nya", "にゃ"), ("nyu", "にゅ"), ("nyo", "にょ"),
    ("hya", "ひゃ"), ("hyu", "ひゅ"), ("hyo", "ひょ"),
    ("mya", "みゃ"), ("myu", "みゅ"), ("myo", "みょ"),
    ("rya", "りゃ"), ("ryu", "りゅ"), ("ryo", "りょ"),
    ("gya", "ぎゃ"), ("gyu", "ぎゅ"), ("gyo", "ぎょ"),
    ("bya", "びゃ"), ("byu", "びゅ"), ("byo", "びょ"),
    ("pya", "ぴゃ"), ("pyu", "ぴゅ"), ("pyo", "ぴょ"),
    ("tsu", "つ"), ("chi", "ち"), ("shi", "し"),
    ("sya", "しゃ"), ("syu", "しゅ"), ("syo", "しょ"),
    ("tya", "ちゃ"), ("tyu", "ちゅ"), ("tyo", "ちょ"),
    ("jya", "じゃ"), ("jyu", "じゅ"), ("jyo", "じょ"),
    ("dya", "ぢゃ"), ("dyu", "ぢゅ"), ("dyo", "ぢょ"),
    ("she", "しぇ"), ("che", "ちぇ"), ("tsa", "つぁ"), ("tsi", "つぃ"), ("tse", "つぇ"), ("tso", "つぉ"),
];

const ROMAJI_2: &[(&str, &str)] = &[
    ("ka", "か"), ("ki", "き"), ("ku", "く"), ("ke", "け"), ("ko", "こ"),
    ("sa", "さ"), ("si", "し"), ("su", "す"), ("se", "せ"), ("so", "そ"),
    ("ta", "た"), ("ti", "ち"), ("tu", "つ"), ("te", "て"), ("to", "と"),
    ("na", "な"), ("ni", "に"), ("nu", "ぬ"), ("ne", "ね"), ("no", "の"),
    ("ha", "は"), ("hi", "ひ"), ("fu", "ふ"), ("hu", "ふ"), ("he", "へ"), ("ho", "ほ"),
    ("ma", "ま"), ("mi", "み"), ("mu", "む"), ("me", "め"), ("mo", "も"),
    ("ya", "や"), ("yu", "ゆ"), ("yo", "よ"),
    ("ra", "ら"), ("ri", "り"), ("ru", "る"), ("re", "れ"), ("ro", "ろ"),
    ("wa", "わ"), ("wi", "ゐ"), ("we", "ゑ"), ("wo", "を"),
    ("ga", "が"), ("gi", "ぎ"), ("gu", "ぐ"), ("ge", "げ"), ("go", "ご"),
    ("za", "ざ"), ("zi", "じ"), ("ji", "じ"), ("zu", "ず"), ("ze", "ぜ"), ("zo", "ぞ"),
    ("da", "だ"), ("di", "ぢ"), ("du", "づ"), ("de", "で"), ("do", "ど"),
    ("ba", "ば"), ("bi", "び"), ("bu", "ぶ"), ("be", "べ"), ("bo", "ぼ"),
    ("pa", "ぱ"), ("pi", "ぴ"), ("pu", "ぷ"), ("pe", "ぺ"), ("po", "ぽ"),
    ("ja", "じゃ"), ("ju", "じゅ"), ("jo", "じょ"), ("je", "じぇ"),
    ("fa", "ふぁ"), ("fi", "ふぃ"), ("fe", "ふぇ"), ("fo", "ふぉ"),
    ("va", "ゔぁ"), ("vi", "ゔぃ"), ("vu", "ゔ"), ("ve", "ゔぇ"), ("vo", "ゔぉ"),
    ("nn", "ん"), ("n'", "ん"),
    ("xa", "ぁ"), ("xi", "ぃ"), ("xu", "ぅ"), ("xe", "ぇ"), ("xo", "ぉ"),
    ("la", "ぁ"), ("li", "ぃ"), ("lu", "ぅ"), ("le", "ぇ"), ("lo", "ぉ"),
];

const ROMAJI_1: &[(&str, &str)] = &[
    ("a", "あ"), ("i", "い"), ("u", "う"), ("e", "え"), ("o", "お"), ("-", "ー"),
];

fn lookup_pair(tbl: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    tbl.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn is_vowel_byte(b: u8) -> bool {
    matches!(b, b'a' | b'i' | b'u' | b'e' | b'o')
}

pub fn romaji_to_hiragana(input: &str) -> String {
    let s = input.to_ascii_lowercase();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() * 3);
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        // Double consonant -> small tsu `っ` (except `n` which emits `ん` via `nn`)
        if i + 1 < bytes.len()
            && b == bytes[i + 1]
            && b.is_ascii_lowercase()
            && !is_vowel_byte(b)
            && b != b'n'
        {
            out.push('っ');
            i += 1;
            continue;
        }
        if i + 3 <= bytes.len() {
            if let Some(k) = lookup_pair(ROMAJI_3, &s[i..i + 3]) {
                out.push_str(k);
                i += 3;
                continue;
            }
        }
        if i + 2 <= bytes.len() {
            if let Some(k) = lookup_pair(ROMAJI_2, &s[i..i + 2]) {
                out.push_str(k);
                i += 2;
                continue;
            }
        }
        if b == b'n' {
            if i + 1 >= bytes.len() {
                out.push('ん');
                i += 1;
                continue;
            }
            let next = bytes[i + 1];
            if !is_vowel_byte(next) && next != b'y' {
                out.push('ん');
                i += 1;
                continue;
            }
        }
        if i + 1 <= bytes.len() {
            if let Some(k) = lookup_pair(ROMAJI_1, &s[i..i + 1]) {
                out.push_str(k);
                i += 1;
                continue;
            }
        }
        out.push(b as char);
        i += 1;
    }
    out
}

pub fn hiragana_to_katakana(hira: &str) -> String {
    hira.chars()
        .map(|c| {
            let cp = c as u32;
            if (0x3041..=0x3096).contains(&cp) {
                char::from_u32(cp + 0x60).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

fn decode_japanese(raw: &str, max_candidates: usize) -> DecodeResult {
    let key = raw.to_ascii_lowercase();
    let hira = romaji_to_hiragana(&key);
    let kata = hiragana_to_katakana(&hira);
    let mut cands: Vec<DecodedCandidate> = Vec::new();
    let mut push = |text: String, score: i32, comment: Option<&str>| {
        if !text.is_empty() && !cands.iter().any(|c| c.text == text) {
            cands.push(DecodedCandidate {
                text,
                matched_len: raw.len(),
                syllables: key.clone(),
                compact_key: key.clone(),
                score,
                comment: comment.map(str::to_owned),
                has_abbrev: false,
                is_typo: false,
            });
        }
    };

    if let Some(kanji) = lookup_pair(JP_KANJI_TABLE, &key) {
        push(kanji.to_owned(), 10_000, None);
    }
    push(hira, 9_000, None);
    push(kata, 8_500, None);
    // Prefix kanji suggestions
    for (rk, kanji) in JP_KANJI_TABLE {
        if *rk != key && rk.starts_with(&key) {
            push((*kanji).to_owned(), 7_000, Some(rk));
        }
    }
    push(raw.to_owned(), 1_000, Some("EN"));
    cands.truncate(max_candidates.max(1).max(32));
    DecodeResult {
        candidates: cands,
        formatted_preedit: key,
    }
}

// =============================================================================
// 3. Korean 2-Set (`두벌식`)
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JamoKind {
    Consonant(char),
    Vowel(char),
}

fn map_qwerty_to_jamo(ch: char) -> Option<JamoKind> {
    use JamoKind::{Consonant as C, Vowel as V};
    Some(match ch {
        // Shift tense consonants & vowels
        'Q' => C('ㅃ'),
        'W' => C('ㅉ'),
        'E' => C('ㄸ'),
        'R' => C('ㄲ'),
        'T' => C('ㅆ'),
        'O' => V('ㅒ'),
        'P' => V('ㅖ'),
        // Standard consonants
        'q' => C('ㅂ'),
        'w' => C('ㅈ'),
        'e' => C('ㄷ'),
        'r' => C('ㄱ'),
        't' => C('ㅅ'),
        'a' => C('ㅁ'),
        's' => C('ㄴ'),
        'd' => C('ㅇ'),
        'f' => C('ㄹ'),
        'g' => C('ㅎ'),
        'z' => C('ㅋ'),
        'x' => C('ㅌ'),
        'c' => C('ㅊ'),
        'v' => C('ㅍ'),
        // Standard vowels (case-insensitive fallback for non-shift uppercase)
        'y' | 'Y' => V('ㅛ'),
        'u' | 'U' => V('ㅕ'),
        'i' | 'I' => V('ㅑ'),
        'o' => V('ㅐ'),
        'p' => V('ㅔ'),
        'h' | 'H' => V('ㅗ'),
        'j' | 'J' => V('ㅓ'),
        'k' | 'K' => V('ㅏ'),
        'l' | 'L' => V('ㅣ'),
        'b' | 'B' => V('ㅠ'),
        'n' | 'N' => V('ㅜ'),
        'm' | 'M' => V('ㅡ'),
        _ => match ch.to_ascii_lowercase() {
            'q' => C('ㅂ'),
            'w' => C('ㅈ'),
            'e' => C('ㄷ'),
            'r' => C('ㄱ'),
            't' => C('ㅅ'),
            'a' => C('ㅁ'),
            's' => C('ㄴ'),
            'd' => C('ㅇ'),
            'f' => C('ㄹ'),
            'g' => C('ㅎ'),
            'z' => C('ㅋ'),
            'x' => C('ㅌ'),
            'c' => C('ㅊ'),
            'v' => C('ㅍ'),
            _ => return None,
        },
    })
}

const CHOSEONG: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ',
    'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];

const JUNGSEONG: [char; 21] = [
    'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ', 'ㅙ',
    'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ', 'ㅞ', 'ㅟ', 'ㅠ', 'ㅡ', 'ㅢ', 'ㅣ',
];

const JONGSEONG: [char; 28] = [
    '\0', 'ㄱ', 'ㄲ', 'ㄳ', 'ㄴ', 'ㄵ', 'ㄶ', 'ㄷ', 'ㄹ', 'ㄺ',
    'ㄻ', 'ㄼ', 'ㄽ', 'ㄾ', 'ㄿ', 'ㅀ', 'ㅁ', 'ㅂ', 'ㅄ', 'ㅅ',
    'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];

fn cho_idx(c: char) -> Option<usize> {
    CHOSEONG.iter().position(|&x| x == c)
}

fn jung_idx(v: char) -> Option<usize> {
    JUNGSEONG.iter().position(|&x| x == v)
}

fn jong_idx(c: char) -> Option<usize> {
    JONGSEONG.iter().position(|&x| x == c).filter(|&i| i > 0)
}

fn combine_vowel(a: char, b: char) -> Option<char> {
    match (a, b) {
        ('ㅗ', 'ㅏ') => Some('ㅘ'),
        ('ㅗ', 'ㅐ') => Some('ㅙ'),
        ('ㅗ', 'ㅣ') => Some('ㅚ'),
        ('ㅜ', 'ㅓ') => Some('ㅝ'),
        ('ㅜ', 'ㅔ') => Some('ㅞ'),
        ('ㅜ', 'ㅣ') => Some('ㅟ'),
        ('ㅡ', 'ㅣ') => Some('ㅢ'),
        _ => None,
    }
}

fn combine_jong(a: char, b: char) -> Option<char> {
    match (a, b) {
        ('ㄱ', 'ㅅ') => Some('ㄳ'),
        ('ㄴ', 'ㅈ') => Some('ㄵ'),
        ('ㄴ', 'ㅎ') => Some('ㄶ'),
        ('ㄹ', 'ㄱ') => Some('ㄺ'),
        ('ㄹ', 'ㅁ') => Some('ㄻ'),
        ('ㄹ', 'ㅂ') => Some('ㄼ'),
        ('ㄹ', 'ㅅ') => Some('ㄽ'),
        ('ㄹ', 'ㅌ') => Some('ㄾ'),
        ('ㄹ', 'ㅍ') => Some('ㄿ'),
        ('ㄹ', 'ㅎ') => Some('ㅀ'),
        ('ㅂ', 'ㅅ') => Some('ㅄ'),
        _ => None,
    }
}

fn split_jong(j: char) -> Option<(char, char)> {
    match j {
        'ㄳ' => Some(('ㄱ', 'ㅅ')),
        'ㄵ' => Some(('ㄴ', 'ㅈ')),
        'ㄶ' => Some(('ㄴ', 'ㅎ')),
        'ㄺ' => Some(('ㄹ', 'ㄱ')),
        'ㄻ' => Some(('ㄹ', 'ㅁ')),
        'ㄼ' => Some(('ㄹ', 'ㅂ')),
        'ㄽ' => Some(('ㄹ', 'ㅅ')),
        'ㄾ' => Some(('ㄹ', 'ㅌ')),
        'ㄿ' => Some(('ㄹ', 'ㅍ')),
        'ㅀ' => Some(('ㄹ', 'ㅎ')),
        'ㅄ' => Some(('ㅂ', 'ㅅ')),
        _ => None,
    }
}

fn compose_syllable(cho: char, jung: char, jong: Option<char>) -> char {
    let l = cho_idx(cho).unwrap_or(0) as u32;
    let v = jung_idx(jung).unwrap_or(0) as u32;
    let t = jong.and_then(jong_idx).unwrap_or(0) as u32;
    char::from_u32(0xAC00 + (l * 21 + v) * 28 + t).unwrap_or(cho)
}

/// Converts a QWERTY key sequence into composed Hangul (`두벌식` / 2-Set).
pub fn compose_korean_2set(input: &str) -> String {
    let mut out = String::new();
    let mut cho: Option<char> = None;
    let mut jung: Option<char> = None;
    let mut jong: Option<char> = None;

    let flush = |out: &mut String, cho: &mut Option<char>, jung: &mut Option<char>, jong: &mut Option<char>| {
        match (*cho, *jung, *jong) {
            (Some(c), Some(v), j) => out.push(compose_syllable(c, v, j)),
            (Some(c), None, _) => out.push(c),
            (None, Some(v), _) => out.push(v),
            _ => {}
        }
        *cho = None;
        *jung = None;
        *jong = None;
    };

    for ch in input.chars() {
        let Some(jamo) = map_qwerty_to_jamo(ch) else {
            flush(&mut out, &mut cho, &mut jung, &mut jong);
            out.push(ch);
            continue;
        };
        match jamo {
            JamoKind::Consonant(c) => match (cho, jung, jong) {
                (None, None, None) => cho = Some(c),
                (Some(_), None, None) => {
                    flush(&mut out, &mut cho, &mut jung, &mut jong);
                    cho = Some(c);
                }
                (Some(_), Some(_), None) => {
                    if jong_idx(c).is_some() {
                        jong = Some(c);
                    } else {
                        flush(&mut out, &mut cho, &mut jung, &mut jong);
                        cho = Some(c);
                    }
                }
                (Some(_), Some(_), Some(existing_j)) => {
                    if let Some(combined) = combine_jong(existing_j, c) {
                        jong = Some(combined);
                    } else {
                        flush(&mut out, &mut cho, &mut jung, &mut jong);
                        cho = Some(c);
                    }
                }
                _ => {
                    flush(&mut out, &mut cho, &mut jung, &mut jong);
                    cho = Some(c);
                }
            },
            JamoKind::Vowel(v) => match (cho, jung, jong) {
                (None, None, None) => jung = Some(v),
                (Some(_), None, None) => jung = Some(v),
                (None, Some(existing_v), None) => {
                    if let Some(cv) = combine_vowel(existing_v, v) {
                        jung = Some(cv);
                    } else {
                        flush(&mut out, &mut cho, &mut jung, &mut jong);
                        jung = Some(v);
                    }
                }
                (Some(_), Some(existing_v), None) => {
                    if let Some(cv) = combine_vowel(existing_v, v) {
                        jung = Some(cv);
                    } else {
                        flush(&mut out, &mut cho, &mut jung, &mut jong);
                        jung = Some(v);
                    }
                }
                (Some(c), Some(existing_v), Some(existing_j)) => {
                    if let Some((stay, move_c)) = split_jong(existing_j) {
                        out.push(compose_syllable(c, existing_v, Some(stay)));
                        cho = Some(move_c);
                        jung = Some(v);
                        jong = None;
                    } else {
                        out.push(compose_syllable(c, existing_v, None));
                        cho = Some(existing_j);
                        jung = Some(v);
                        jong = None;
                    }
                }
                _ => {
                    flush(&mut out, &mut cho, &mut jung, &mut jong);
                    jung = Some(v);
                }
            },
        }
    }
    flush(&mut out, &mut cho, &mut jung, &mut jong);
    out
}

fn decode_korean(raw: &str, max_candidates: usize) -> DecodeResult {
    let hangul = compose_korean_2set(raw);
    let mut cands = Vec::new();
    if !hangul.is_empty() {
        cands.push(DecodedCandidate {
            text: hangul.clone(),
            matched_len: raw.len(),
            syllables: raw.to_owned(),
            compact_key: raw.to_owned(),
            score: 10_000,
            comment: None,
            has_abbrev: false,
            is_typo: false,
        });
    }
    if hangul != raw {
        cands.push(DecodedCandidate {
            text: raw.to_owned(),
            matched_len: raw.len(),
            syllables: raw.to_owned(),
            compact_key: raw.to_owned(),
            score: 1_000,
            comment: Some("EN".to_owned()),
            has_abbrev: false,
            is_typo: false,
        });
    }
    cands.truncate(max_candidates.max(1));
    DecodeResult {
        candidates: cands,
        formatted_preedit: if hangul.is_empty() {
            raw.to_owned()
        } else {
            hangul
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn wubi86_codes_and_prefix_work() {
        let r1 = decode_wubi86("wq", 7);
        assert!(r1.candidates.iter().any(|c| c.text == "你"));
        let r2 = decode_wubi86("k", 7);
        assert_eq!(r2.candidates[0].text, "中");
        let r3 = decode_wubi86("wqvb", 7);
        assert_eq!(r3.candidates[0].text, "你好");
        let rw = decode_wubi86("wzv", 7);
        assert!(!rw.candidates.is_empty() || !decode_wubi86("wqzb", 7).candidates.is_empty());
    }

    #[test]
    fn japanese_romaji_converts_hiragana_katakana_and_kanji() {
        assert_eq!(romaji_to_hiragana("konnnichiha"), "こんにちは");
        assert_eq!(decode_japanese("konnichiwa", 7).candidates[0].text, "こんにちは");
        assert_eq!(romaji_to_hiragana("kitte"), "きって");
        assert_eq!(hiragana_to_katakana("だえもん"), "ダエモン");
        let r = decode_japanese("nihon", 7);
        assert_eq!(r.candidates[0].text, "日本");
        assert!(r.candidates.iter().any(|c| c.text == "にほん"));
        assert!(r.candidates.iter().any(|c| c.text == "ニホン"));
    }

    #[test]
    fn korean_2set_composes_hangul_syllables_and_re_syllabifies() {
        // `dkssud` -> 안녕
        assert_eq!(compose_korean_2set("dkssud"), "안녕");
        // `gksrmf` -> 한글
        assert_eq!(compose_korean_2set("gksrmf"), "한글");
        // Shift tense: `Rk` -> 까, `Qk` -> 빠
        assert_eq!(compose_korean_2set("Rk"), "까");
        assert_eq!(compose_korean_2set("Qk"), "빠");
        // Vowel re-syllabification: `rksk` -> 가나
        assert_eq!(compose_korean_2set("rksk"), "가나");
        // Compound vowel & coda: `dhk` -> 와, `rkqt` -> 값
        assert_eq!(compose_korean_2set("dhk"), "와");
        assert_eq!(compose_korean_2set("rkqt"), "값");
    }

    #[test]
    fn dispatch_matches_all_alt_schemes() {
        let mut seen = HashMap::new();
        for (sc, inp) in [
            (PinyinScheme::Wubi86, "k"),
            (PinyinScheme::JapaneseRomaji, "tokyo"),
            (PinyinScheme::Korean2Set, "dkssud"),
        ] {
            let res = decode_alt_scheme(inp, sc, 7);
            assert!(!res.candidates.is_empty());
            seen.insert(inp, res.candidates[0].text.clone());
        }
        assert_eq!(seen.get("k").map(String::as_str), Some("中"));
        assert_eq!(seen.get("tokyo").map(String::as_str), Some("東京"));
        assert_eq!(seen.get("dkssud").map(String::as_str), Some("안녕"));
    }
}
