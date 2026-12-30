// SPDX-License-Identifier: Apache-2.0
//! Minimal clean-room M1 pinyin lexicon for everyday Simplified Chinese.
//!
//! Contains only self-authored high-frequency everyday words and characters.
//! Designed as a lightweight placeholder prior to the memory-mapped lexicon
//! planned for later milestones.

use std::collections::HashMap;

/// A single lexicon entry with a relative frequency score (higher is better).
#[derive(Debug, Clone, Copy)]
pub struct LexiconEntry {
    pub text: &'static str,
    pub score: i32,
}

/// A decoded candidate produced by lexicon lookup or greedy segmentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexiconMatch {
    pub text: String,
    pub matched_len: usize,
    pub score: i32,
}

/// Compact in-memory lexicon backed by static everyday entries.
#[derive(Debug)]
pub struct Lexicon {
    entries: HashMap<&'static str, Vec<LexiconEntry>>,
    max_key_len: usize,
}

impl Default for Lexicon {
    fn default() -> Self {
        Self::new()
    }
}

impl Lexicon {
    pub fn new() -> Self {
        Self::starter()
    }

    /// Creates the built-in clean-room starter lexicon.
    pub fn starter() -> Self {
        let mut entries: HashMap<&'static str, Vec<LexiconEntry>> = HashMap::new();
        let mut max_key_len = 0usize;

        for &(pinyin, text, score) in BASE_ENTRIES {
            max_key_len = max_key_len.max(pinyin.len());
            entries
                .entry(pinyin)
                .or_default()
                .push(LexiconEntry { text, score });
        }

        for list in entries.values_mut() {
            list.sort_by(|a, b| b.score.cmp(&a.score));
        }

        Self {
            entries,
            max_key_len,
        }
    }

    /// Returns an iterator over all `(pinyin, word, score)` base entries.
    pub fn iter_entries(&self) -> impl Iterator<Item = (&'static str, &'static str, i32)> {
        BASE_ENTRIES.iter().copied()
    }

    /// Returns the static slice of clean-room starter entries `(pinyin, word, score)`.
    pub fn base_entries() -> &'static [(&'static str, &'static str, i32)] {
        BASE_ENTRIES
    }

    pub fn len(&self) -> usize {
        BASE_ENTRIES.len()
    }

    pub fn is_empty(&self) -> bool {
        BASE_ENTRIES.is_empty()
    }

    /// Look up candidates for a lowercase ASCII pinyin input string.
    ///
    /// Order:
    /// 1. Exact full-string matches (highest score first).
    /// 2. Greedy longest-match segmented phrase (if > 1 segment and covers all input).
    /// 3. Longest matching prefix words/characters (to support incremental selection).
    pub fn lookup(&self, preedit: &str) -> Vec<LexiconMatch> {
        let input = preedit.trim();
        if input.is_empty() {
            return Vec::new();
        }

        let mut results: Vec<LexiconMatch> = Vec::new();
        let mut seen: Vec<(String, usize)> = Vec::new();

        let push_unique = |results: &mut Vec<LexiconMatch>,
                           seen: &mut Vec<(String, usize)>,
                           text: String,
                           matched_len: usize,
                           score: i32| {
            let key = (text.clone(), matched_len);
            if !seen.contains(&key) {
                seen.push(key);
                results.push(LexiconMatch {
                    text,
                    matched_len,
                    score,
                });
            }
        };

        // 1. Exact full matches.
        if let Some(exact) = self.entries.get(input) {
            for e in exact {
                push_unique(&mut results, &mut seen, e.text.to_owned(), input.len(), e.score + 10_000);
            }
        }

        // 2. Greedy longest-match segmentation across the full input.
        let segments = self.segment_greedy(input);
        if segments.len() > 1 {
            let mut combined = String::new();
            let mut covered = 0usize;
            let mut seg_score = 0i32;
            let mut all_matched = true;
            for seg in &segments {
                if let Some(list) = self.entries.get(*seg) {
                    combined.push_str(list[0].text);
                    covered += seg.len();
                    seg_score += list[0].score;
                } else {
                    all_matched = false;
                    break;
                }
            }
            if all_matched && covered == input.len() {
                let avg = seg_score / (segments.len() as i32);
                push_unique(&mut results, &mut seen, combined, input.len(), avg + 5_000);
            }
        }

        // 3. Matching prefixes (longest first down to 1 byte) for partial selection.
        let max_prefix = input.len().min(self.max_key_len);
        for end in (1..=max_prefix).rev() {
            if end == input.len() {
                continue;
            }
            let prefix = &input[..end];
            if let Some(list) = self.entries.get(prefix) {
                // Only add prefixes that leave a plausible remainder or are single syllables.
                let is_boundary = self.starts_with_known_prefix(&input[end..]);
                let bonus = if is_boundary { 2_000 } else { 0 };
                for e in list.iter().take(if end == input.len() { 10 } else { 5 }) {
                    push_unique(
                        &mut results,
                        &mut seen,
                        e.text.to_owned(),
                        end,
                        e.score + bonus + (end as i32) * 10,
                    );
                }
            }
        }

        // 4. Fallback: if nothing matched exactly or by prefix, try starting-with keys (abbreviated/incomplete).
        if results.is_empty() {
            let mut prefix_hits: Vec<(&'static str, &LexiconEntry)> = Vec::new();
            for (&key, list) in &self.entries {
                if key.starts_with(input) {
                    if let Some(best) = list.first() {
                        prefix_hits.push((key, best));
                    }
                }
            }
            prefix_hits.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| b.1.score.cmp(&a.1.score)));
            for (_, entry) in prefix_hits.into_iter().take(10) {
                push_unique(&mut results, &mut seen, entry.text.to_owned(), input.len(), entry.score);
            }
        }

        // Keep exact/full matches strictly before partial matches, then descending score.
        results.sort_by(|a, b| {
            let a_full = a.matched_len == input.len();
            let b_full = b.matched_len == input.len();
            b_full
                .cmp(&a_full)
                .then_with(|| b.score.cmp(&a.score))
        });

        results
    }

    /// Segment a lowercase pinyin string using greedy longest-match.
    pub fn segment_greedy<'a>(&self, input: &'a str) -> Vec<&'a str> {
        let mut out = Vec::new();
        let mut pos = 0usize;
        let total = input.len();

        while pos < total {
            let remaining = &input[pos..];
            let max_try = remaining.len().min(self.max_key_len);
            let mut matched = None;

            for len in (1..=max_try).rev() {
                let slice = &remaining[..len];
                if self.entries.contains_key(slice) {
                    // Prefer splits that don't strand an unmatchable single trailing letter
                    // unless no better split exists.
                    let rest = &remaining[len..];
                    if rest.is_empty() || self.starts_with_known_prefix(rest) {
                        matched = Some(len);
                        break;
                    }
                    if matched.is_none() {
                        matched = Some(len);
                    }
                }
            }

            if let Some(len) = matched {
                out.push(&remaining[..len]);
                pos += len;
            } else {
                out.push(&remaining[..1]);
                pos += 1;
            }
        }

        out
    }

    fn starts_with_known_prefix(&self, s: &str) -> bool {
        if s.is_empty() {
            return true;
        }
        let max_try = s.len().min(self.max_key_len);
        for len in (1..=max_try).rev() {
            if self.entries.contains_key(&s[..len]) {
                return true;
            }
        }
        self.entries.keys().any(|k| k.starts_with(s))
    }
}

/// Clean-room everyday Simplified Chinese base entries (~400 entries).
/// Strictly free of third-party GPL dictionaries and game-specific callout terms.
const BASE_ENTRIES: &[(&str, &str, i32)] = &[
    // Greetings & polite phrases
    ("nihao", "你好", 1000),
    ("nihao", "拟好", 400),
    ("nihao", "你豪", 200),
    ("nihao", "泥号", 120),
    ("nihao", "腻好", 100),
    ("nihaoma", "你好吗", 920),
    ("ninhao", "您好", 950),
    ("dajiahao", "大家好", 920),
    ("zaoshanghao", "早上好", 900),
    ("wanshanghao", "晚上好", 890),
    ("wanan", "晚安", 910),
    ("zaoan", "早安", 880),
    ("xiexie", "谢谢", 990),
    ("xiexie", "写写", 300),
    ("xiexie", "歇歇", 250),
    ("bukeqi", "不客气", 930),
    ("duibuqi", "对不起", 940),
    ("meiguanxi", "没关系", 930),
    ("meiwenti", "没问题", 960),
    ("keyi", "可以", 980),
    ("keyi", "刻意", 300),
    ("keyi", "可疑", 260),
    ("buxing", "不行", 920),
    ("haode", "好的", 970),
    ("haode", "好得", 280),
    ("meishier", "没事儿", 780),
    ("meishi", "没事", 900),
    ("meishi", "美食", 870),
    ("zaijian", "再见", 940),
    ("baituole", "拜托了", 760),
    ("xinku", "辛苦", 850),
    ("xinkule", "辛苦了", 870),
    ("qingwen", "请问", 910),
    ("qing", "请", 900),
    ("qing", "轻", 820),
    ("qing", "清", 810),
    ("qing", "情", 800),
    ("qing", "青", 780),
    ("qing", "晴", 740),
    ("mashang", "马上", 940),
    ("shaodeng", "稍等", 890),
    ("dengyixia", "等一下", 910),
    ("dengdeng", "等等", 880),
    // Language, input, computing & tools
    ("zhongwen", "中文", 1000),
    ("zhongwen", "重温", 420),
    ("zhongwen", "仲文", 180),
    ("yingwen", "英文", 960),
    ("yingyu", "英语", 920),
    ("hanyu", "汉语", 880),
    ("shurufa", "输入法", 990),
    ("shuru", "输入", 950),
    ("shuchu", "输出", 910),
    ("shuru", "熟人", 100),
    ("shuangpin", "双拼", 940),
    ("xiaohe", "小鹤", 900),
    ("ziranma", "自然码", 900),
    ("weiruan", "微软", 920),
    ("yingxionglianmeng", "英雄联盟", 960),
    ("yingxiong", "英雄", 920),
    ("lianmeng", "联盟", 910),
    ("jiuzhidao", "就知道", 950),
    ("wanji", "玩机", 910),
    ("wangji", "忘记", 950),
    ("zhongjian", "中间", 940),
    ("zhongjianye", "中间页", 890),
    ("zhongjiaoyu", "中教育", 860),
    ("zhongji", "中级", 890),
    ("zhongxin", "中心", 930),
    ("zhongjiang", "中奖", 900),
    ("zhongguoren", "中国人", 940),
    ("gongcheng", "工程", 920),
    ("gongju", "工具", 930),
    ("gongxiang", "共享", 900),
    ("diannao", "电脑", 980),
    ("shouji", "手机", 970),
    ("pingmu", "屏幕", 900),
    ("jianpan", "键盘", 930),
    ("shubiao", "鼠标", 920),
    ("erji", "耳机", 890),
    ("xitong", "系统", 940),
    ("ruanjian", "软件", 940),
    ("yingjian", "硬件", 880),
    ("chengxu", "程序", 930),
    ("daima", "代码", 950),
    ("wenjian", "文件", 940),
    ("wenjianjia", "文件夹", 900),
    ("wangluo", "网络", 930),
    ("wangye", "网页", 890),
    ("wangzhan", "网站", 900),
    ("liulanqi", "浏览器", 910),
    ("sousuo", "搜索", 920),
    ("chaxun", "查询", 880),
    ("shezhi", "设置", 940),
    ("gengxin", "更新", 930),
    ("xiazai", "下载", 940),
    ("shangchuan", "上传", 900),
    ("anzhuang", "安装", 920),
    ("xiezai", "卸载", 860),
    ("qiehuan", "切换", 910),
    ("baocun", "保存", 940),
    ("shanchu", "删除", 920),
    ("fuzhi", "复制", 910),
    ("zhantie", "粘贴", 900),
    ("chexiao", "撤销", 870),
    ("queding", "确定", 950),
    ("quxiao", "取消", 940),
    ("guanbi", "关闭", 920),
    ("dakai", "打开", 950),
    ("chongqi", "重启", 880),
    ("denglu", "登录", 920),
    ("zhuce", "注册", 900),
    ("mima", "密码", 940),
    ("zhanghao", "账号", 930),
    ("youxiang", "邮箱", 910),
    ("xiaoxi", "消息", 940),
    ("tongzhi", "通知", 900),
    ("jietu", "截图", 890),
    ("fanyi", "翻译", 930),
    ("ciku", "词库", 880),
    ("pinyin", "拼音", 960),
    ("hanzi", "汉字", 940),
    ("shijie", "世界", 970),
    ("shijie", "视角", 480),
    ("shijie", "时节", 350),
    ("youxi", "游戏", 960),
    ("youxi", "有戏", 400),
    ("youxi", "优衣", 120),
    ("ceshi", "测试", 950),
    ("kaifa", "开发", 930),
    ("gongneng", "功能", 920),
    ("jiemian", "界面", 900),
    ("xianshi", "显示", 910),
    ("xianshi", "现实", 860),
    ("yincang", "隐藏", 870),
    ("sudu", "速度", 910),
    ("xingneng", "性能", 900),
    ("neicun", "内存", 920),
    ("wending", "稳定", 910),
    ("liuchang", "流畅", 920),
    ("jieshou", "接受", 880),
    ("fasong", "发送", 930),
    ("huifu", "回复", 930),
    ("banben", "版本", 910),
    ("rizhi", "日志", 870),
    ("cuowu", "错误", 920),
    ("wenti", "问题", 970),
    ("daan", "答案", 910),
    ("fangan", "方案", 900),
    ("jihua", "计划", 910),
    ("xiangmu", "项目", 930),
    ("renwu", "任务", 920),
    ("shuju", "数据", 930),
    ("jiegou", "结构", 880),
    ("mokuai", "模块", 860),
    ("jiekou", "接口", 890),
    ("baogao", "报告", 880),
    ("jilu", "记录", 900),
    ("xiguan", "习惯", 900),
    ("kuaidi", "快递", 890),
    // Common everyday verbs & adjectives
    ("women", "我们", 990),
    ("nimen", "你们", 960),
    ("tamen", "他们", 970),
    ("tamen", "她们", 850),
    ("tamen", "它们", 800),
    ("ziji", "自己", 960),
    ("dajia", "大家", 960),
    ("bieren", "别人", 900),
    ("pengyou", "朋友", 960),
    ("tongshi", "同事", 920),
    ("tongxue", "同学", 910),
    ("laoshi", "老师", 930),
    ("jiaren", "家人", 910),
    ("baba", "爸爸", 920),
    ("mama", "妈妈", 920),
    ("haizi", "孩子", 910),
    ("xianzai", "现在", 980),
    ("jintian", "今天", 980),
    ("mingtian", "明天", 970),
    ("zuotian", "昨天", 950),
    ("houtian", "后天", 860),
    ("shijian", "时间", 970),
    ("shijian", "事件", 800),
    ("shijian", "实践", 720),
    ("shihou", "时候", 960),
    ("yihou", "以后", 940),
    ("yiqian", "以前", 920),
    ("zhihou", "之后", 930),
    ("zhiqian", "之前", 920),
    ("zaoshang", "早上", 920),
    ("zhongwu", "中午", 910),
    ("xiawu", "下午", 920),
    ("wanshang", "晚上", 930),
    ("zhoumo", "周末", 900),
    ("xingqi", "星期", 890),
    ("shenme", "什么", 990),
    ("zenme", "怎么", 970),
    ("weishenme", "为什么", 960),
    ("nali", "哪里", 940),
    ("zheli", "这里", 950),
    ("zher", "这儿", 860),
    ("nar", "那儿", 850),
    ("zheyang", "这样", 960),
    ("nayang", "那样", 910),
    ("zhege", "这个", 980),
    ("nage", "那个", 970),
    ("duoshao", "多少", 940),
    ("duole", "多了", 840),
    ("zhidao", "知道", 980),
    ("buzhidao", "不知道", 950),
    ("mingbai", "明白", 930),
    ("lijie", "理解", 910),
    ("juede", "觉得", 960),
    ("renwei", "认为", 920),
    ("xiwang", "希望", 940),
    ("xiangyao", "想要", 920),
    ("xuyao", "需要", 960),
    ("yinggai", "应该", 950),
    ("bixu", "必须", 920),
    ("keneng", "可能", 960),
    ("yiding", "一定", 950),
    ("kending", "肯定", 920),
    ("yijing", "已经", 970),
    ("haishi", "还是", 960),
    ("huozhe", "或者", 930),
    ("yinwei", "因为", 970),
    ("suoyi", "所以", 970),
    ("danshi", "但是", 960),
    ("buguo", "不过", 930),
    ("erqie", "而且", 930),
    ("suiran", "虽然", 920),
    ("ruguo", "如果", 960),
    ("zhishi", "只是", 930),
    ("zhishi", "知识", 900),
    ("zhishi", "指示", 760),
    ("jiushi", "就是", 970),
    ("bushi", "不是", 970),
    ("meiyou", "没有", 980),
    ("buyao", "不要", 960),
    ("buyong", "不用", 940),
    ("buneng", "不能", 950),
    ("buhui", "不会", 940),
    ("feichang", "非常", 960),
    ("tebie", "特别", 940),
    ("bijiao", "比较", 940),
    ("henhao", "很好", 930),
    ("bucuo", "不错", 940),
    ("lihai", "厉害", 910),
    ("kuaile", "快乐", 920),
    ("kaixin", "开心", 930),
    ("gaoxing", "高兴", 900),
    ("shufu", "舒服", 890),
    ("fangbian", "方便", 920),
    ("jiandan", "简单", 930),
    ("rongyi", "容易", 920),
    ("kunnan", "困难", 910),
    ("mafan", "麻烦", 910),
    ("zhongyao", "重要", 940),
    ("zhengque", "正确", 920),
    ("qingchu", "清楚", 920),
    ("anquan", "安全", 930),
    ("kuai", "快", 910),
    ("kuaidian", "快点", 900),
    ("man", "慢", 870),
    ("deng", "等", 890),
    ("deng", "灯", 830),
    ("kaishi", "开始", 960),
    ("jieshu", "结束", 940),
    ("jixu", "继续", 930),
    ("tingzhi", "停止", 910),
    ("wancheng", "完成", 950),
    ("zhunbei", "准备", 930),
    ("xuanze", "选择", 930),
    ("jiancha", "检查", 920),
    ("xiugai", "修改", 920),
    ("shiyong", "使用", 960),
    ("bangzhu", "帮助", 940),
    ("bangmang", "帮忙", 910),
    ("zhichi", "支持", 930),
    ("tongyi", "同意", 910),
    ("jujue", "拒绝", 870),
    ("gaosu", "告诉", 930),
    ("shuohua", "说话", 900),
    ("liaotian", "聊天", 920),
    ("taolun", "讨论", 890),
    ("jianyi", "建议", 920),
    ("yijian", "意见", 890),
    ("shishi", "试试", 920),
    ("shishi", "事实", 880),
    ("chakan", "查看", 910),
    ("kandao", "看到", 940),
    ("tingdao", "听到", 910),
    ("zhaodao", "找到", 930),
    ("dedao", "得到", 900),
    ("yudao", "遇到", 910),
    ("huidao", "回到", 900),
    ("chufa", "出发", 890),
    ("xiuxi", "休息", 930),
    ("gongzuo", "工作", 960),
    ("xuexi", "学习", 950),
    ("chifan", "吃饭", 940),
    ("heshui", "喝水", 900),
    ("shuijiao", "睡觉", 920),
    ("yundong", "运动", 900),
    ("lvyou", "旅游", 880),
    ("tianqi", "天气", 930),
    ("xiayu", "下雨", 890),
    ("taiyang", "太阳", 880),
    ("dongtian", "冬天", 870),
    ("xiatian", "夏天", 870),
    ("chuntian", "春天", 860),
    ("qiutian", "秋天", 860),
    ("yinyue", "音乐", 920),
    ("dianying", "电影", 920),
    ("zhaopian", "照片", 900),
    ("shipin", "视频", 930),
    ("tupian", "图片", 920),
    ("wenzhang", "文章", 900),
    ("xinwen", "新闻", 910),
    ("gushi", "故事", 890),
    ("difang", "地方", 940),
    ("chengshi", "城市", 900),
    ("guojia", "国家", 920),
    ("beijing", "北京", 940),
    ("shanghai", "上海", 940),
    ("guangzhou", "广州", 900),
    ("shenzhen", "深圳", 910),
    ("hangzhou", "杭州", 890),
    ("chengdu", "成都", 880),
    ("zhongguo", "中国", 960),
    ("gongsi", "公司", 930),
    ("xuexiao", "学校", 920),
    ("yiyuan", "医院", 900),
    ("yinhang", "银行", 900),
    ("shangdian", "商店", 870),
    ("chaoshi", "超市", 890),
    ("canting", "餐厅", 880),
    ("kafei", "咖啡", 890),
    ("naicha", "奶茶", 880),
    ("qian", "钱", 920),
    ("qian", "前", 910),
    ("qian", "千", 880),
    ("jiage", "价格", 900),
    ("pianyi", "便宜", 880),
    ("haochi", "好吃", 900),
    ("haokan", "好看", 910),
    ("haowan", "好玩", 890),
    ("haoting", "好听", 880),
    ("yisi", "意思", 930),
    ("youqu", "有趣", 890),
    ("wuliao", "无聊", 880),
    ("shengqi", "生气", 880),
    ("danxin", "担心", 890),
    ("fangxin", "放心", 910),
    ("zhuyi", "注意", 930),
    ("xiaoxin", "小心", 910),
    ("jiayou", "加油", 920),
    ("chenggong", "成功", 930),
    ("shibai", "失败", 900),
    ("nuli", "努力", 910),
    ("fangqi", "放弃", 880),
    ("jianchi", "坚持", 900),
    ("gaibian", "改变", 910),
    ("fazhan", "发展", 910),
    ("yingxiang", "影响", 910),
    ("guanxi", "关系", 930),
    ("qingkuang", "情况", 920),
    ("yuanyin", "原因", 920),
    ("jieguo", "结果", 930),
    ("fangfa", "方法", 930),
    ("jihui", "机会", 910),
    ("jingyan", "经验", 900),
    ("nengli", "能力", 910),
    ("sheji", "设计", 910),
    ("chanpin", "产品", 920),
    ("yonghu", "用户", 940),
    ("tiyan", "体验", 920),
    ("fengge", "风格", 890),
    ("yanse", "颜色", 900),
    ("daxiao", "大小", 900),
    ("weizhi", "位置", 910),
    ("fangxiang", "方向", 890),
    ("shuliang", "数量", 880),
    ("zhiliang", "质量", 900),
    ("mubiao", "目标", 910),
    ("xiaolv", "效率", 910),
    ("yigong", "一共", 890),
    ("yiban", "一般", 910),
    ("yiqi", "一起", 940),
    ("yixia", "一下", 960),
    ("yidian", "一点", 930),
    ("yixie", "一些", 940),
    ("yizhi", "一直", 940),
    ("zhijie", "直接", 930),
    ("zhengzai", "正在", 940),
    ("gangcai", "刚才", 910),
    ("zhongyu", "终于", 900),
    ("huran", "忽然", 860),
    ("turan", "突然", 900),
    ("yiran", "依然", 870),
    ("rengran", "仍然", 860),
    ("jihu", "几乎", 880),
    ("dayue", "大约", 860),
    ("zuoyou", "左右", 890),
    ("qishi", "其实", 940),
    ("suizhe", "随着", 870),
    ("guanyu", "关于", 920),
    ("duiyu", "对于", 910),
    ("chuyu", "处于", 830),
    ("genju", "根据", 910),
    ("tongguo", "通过", 930),
    ("anzhao", "按照", 890),
    ("baokuo", "包括", 900),
    ("chule", "除了", 900),
    ("liru", "例如", 890),
    ("biru", "比如", 930),
    ("yinci", "因此", 890),
    ("raner", "然而", 870),
    ("jinguan", "尽管", 880),
    // Common single characters / syllables for greedy composition & partial selection
    ("a", "啊", 900),
    ("a", "阿", 700),
    ("ai", "爱", 950),
    ("ai", "哎", 760),
    ("an", "按", 880),
    ("an", "安", 860),
    ("ba", "吧", 940),
    ("ba", "把", 920),
    ("ba", "八", 840),
    ("bai", "白", 880),
    ("bai", "百", 850),
    ("ban", "版", 870),
    ("ban", "办", 850),
    ("ban", "半", 830),
    ("bang", "帮", 900),
    ("bao", "包", 880),
    ("bao", "报", 860),
    ("bei", "被", 920),
    ("bei", "北", 870),
    ("ben", "本", 910),
    ("bi", "比", 900),
    ("bi", "笔", 820),
    ("bian", "变", 890),
    ("bian", "边", 870),
    ("biao", "表", 890),
    ("bie", "别", 900),
    ("bing", "并", 880),
    ("bu", "不", 990),
    ("bu", "部", 860),
    ("bu", "步", 830),
    ("cai", "才", 920),
    ("can", "参", 840),
    ("cao", "草", 810),
    ("ce", "测", 860),
    ("ceng", "层", 830),
    ("cha", "查", 880),
    ("cha", "差", 850),
    ("chang", "长", 910),
    ("chang", "常", 890),
    ("chao", "超", 850),
    ("che", "车", 900),
    ("chen", "沉", 790),
    ("cheng", "成", 920),
    ("cheng", "程", 870),
    ("chi", "吃", 910),
    ("chong", "重", 870),
    ("chu", "出", 930),
    ("chu", "处", 860),
    ("chuan", "传", 870),
    ("chuan", "穿", 820),
    ("ci", "次", 900),
    ("ci", "词", 880),
    ("cong", "从", 930),
    ("cuo", "错", 890),
    ("da", "大", 960),
    ("da", "打", 940),
    ("dai", "带", 900),
    ("dai", "代", 880),
    ("dan", "但", 920),
    ("dan", "单", 880),
    ("dang", "当", 920),
    ("dao", "到", 960),
    ("dao", "道", 910),
    ("de", "的", 1000),
    ("de", "得", 920),
    ("de", "地", 890),
    ("di", "第", 910),
    ("di", "低", 860),
    ("di", "地", 850),
    ("dian", "点", 940),
    ("dian", "电", 920),
    ("diao", "调", 850),
    ("ding", "定", 900),
    ("dong", "动", 900),
    ("dong", "懂", 870),
    ("dong", "东", 860),
    ("dou", "都", 970),
    ("du", "读", 880),
    ("du", "度", 860),
    ("duan", "短", 850),
    ("dui", "对", 950),
    ("duo", "多", 950),
    ("e", "饿", 820),
    ("er", "二", 900),
    ("er", "而", 890),
    ("er", "儿", 840),
    ("fa", "发", 940),
    ("fa", "法", 900),
    ("fan", "反", 870),
    ("fan", "饭", 860),
    ("fang", "方", 910),
    ("fang", "放", 890),
    ("fei", "非", 890),
    ("fei", "飞", 850),
    ("fen", "分", 920),
    ("feng", "风", 860),
    ("fu", "服", 870),
    ("fu", "复", 850),
    ("gai", "该", 900),
    ("gai", "改", 890),
    ("gan", "干", 880),
    ("gan", "感", 870),
    ("gang", "刚", 890),
    ("gao", "高", 920),
    ("ge", "个", 980),
    ("ge", "各", 860),
    ("gei", "给", 950),
    ("gen", "跟", 910),
    ("geng", "更", 930),
    ("gong", "工", 910),
    ("gong", "公", 890),
    ("gou", "够", 870),
    ("gu", "古", 820),
    ("guan", "关", 910),
    ("guan", "管", 870),
    ("guang", "光", 860),
    ("gui", "贵", 850),
    ("guo", "过", 950),
    ("guo", "国", 920),
    ("guo", "果", 880),
    ("hai", "还", 950),
    ("hai", "海", 870),
    ("han", "汉", 880),
    ("hang", "行", 850),
    ("hao", "好", 980),
    ("hao", "号", 890),
    ("he", "和", 970),
    ("he", "喝", 860),
    ("he", "鹤", 780),
    ("hei", "黑", 870),
    ("hen", "很", 960),
    ("hong", "红", 880),
    ("hou", "后", 940),
    ("hu", "户", 850),
    ("hua", "话", 910),
    ("hua", "化", 890),
    ("hua", "花", 860),
    ("huan", "换", 890),
    ("huan", "欢", 860),
    ("hui", "会", 970),
    ("hui", "回", 930),
    ("huo", "或", 880),
    ("huo", "活", 870),
    ("ji", "几", 920),
    ("ji", "记", 900),
    ("ji", "机", 890),
    ("ji", "级", 860),
    ("jia", "家", 940),
    ("jia", "加", 910),
    ("jian", "见", 920),
    ("jian", "件", 900),
    ("jian", "间", 890),
    ("jiang", "将", 890),
    ("jiang", "讲", 870),
    ("jiao", "叫", 920),
    ("jiao", "交", 880),
    ("jie", "接", 910),
    ("jie", "界", 880),
    ("jie", "解", 870),
    ("jin", "进", 930),
    ("jin", "今", 910),
    ("jin", "近", 880),
    ("jing", "经", 920),
    ("jing", "精", 850),
    ("jiu", "就", 980),
    ("jiu", "九", 860),
    ("jiu", "久", 840),
    ("ju", "句", 880),
    ("ju", "据", 870),
    ("jue", "觉", 880),
    ("kai", "开", 950),
    ("kan", "看", 960),
    ("kao", "考", 850),
    ("ke", "可", 950),
    ("ke", "客", 870),
    ("ke", "课", 850),
    ("kong", "空", 880),
    ("kou", "口", 880),
    ("ku", "库", 840),
    ("kui", "亏", 760),
    ("la", "啦", 880),
    ("la", "拉", 850),
    ("lai", "来", 970),
    ("lan", "蓝", 840),
    ("lao", "老", 910),
    ("le", "了", 990),
    ("lei", "类", 880),
    ("leng", "冷", 840),
    ("li", "里", 950),
    ("li", "理", 890),
    ("li", "力", 870),
    ("lian", "连", 880),
    ("liang", "两", 930),
    ("liang", "亮", 850),
    ("lin", "林", 810),
    ("ling", "零", 840),
    ("liu", "六", 870),
    ("liu", "流", 860),
    ("lu", "路", 890),
    ("lv", "绿", 840),
    ("lv", "旅", 830),
    ("lve", "略", 820),
    ("ma", "吗", 960),
    ("ma", "嘛", 830),
    ("ma", "码", 850),
    ("mai", "买", 910),
    ("mai", "卖", 860),
    ("man", "满", 850),
    ("mang", "忙", 880),
    ("mao", "猫", 860),
    ("me", "么", 920),
    ("mei", "没", 960),
    ("mei", "每", 900),
    ("mei", "美", 880),
    ("men", "们", 950),
    ("men", "门", 890),
    ("meng", "梦", 870),
    ("meng", "盟", 840),
    ("mi", "米", 850),
    ("mian", "面", 910),
    ("ming", "明", 920),
    ("ming", "名", 890),
    ("na", "那", 960),
    ("na", "哪", 920),
    ("na", "拿", 870),
    ("nan", "难", 890),
    ("nan", "男", 860),
    ("nan", "南", 840),
    ("ne", "呢", 930),
    ("nei", "内", 900),
    ("neng", "能", 960),
    ("ni", "你", 990),
    ("ni", "拟", 500),
    ("nian", "年", 940),
    ("nin", "您", 920),
    ("nong", "弄", 840),
    ("nu", "努", 820),
    ("nv", "女", 880),
    ("nve", "虐", 790),
    ("o", "哦", 900),
    ("pa", "怕", 850),
    ("pai", "排", 850),
    ("pan", "盘", 840),
    ("pang", "旁", 830),
    ("pao", "跑", 860),
    ("pei", "配", 850),
    ("peng", "碰", 830),
    ("pi", "批", 820),
    ("pian", "片", 870),
    ("piao", "票", 850),
    ("pin", "拼", 890),
    ("pin", "品", 870),
    ("ping", "平", 880),
    ("ping", "屏", 850),
    ("pu", "普", 820),
    ("qi", "起", 940),
    ("qi", "七", 870),
    ("qi", "气", 860),
    ("qian", "千", 860),
    ("qiang", "强", 870),
    ("qiao", "桥", 800),
    ("qie", "切", 860),
    ("qin", "亲", 840),
    ("qiu", "求", 870),
    ("qu", "去", 960),
    ("qu", "取", 870),
    ("quan", "全", 910),
    ("que", "确", 880),
    ("ran", "然", 880),
    ("rang", "让", 930),
    ("re", "热", 880),
    ("ren", "人", 960),
    ("ren", "认", 890),
    ("ri", "日", 880),
    ("rong", "容", 850),
    ("ru", "如", 910),
    ("ru", "入", 890),
    ("ruan", "软", 840),
    ("san", "三", 920),
    ("se", "色", 870),
    ("sha", "啥", 850),
    ("shan", "删", 860),
    ("shan", "山", 840),
    ("shang", "上", 960),
    ("shao", "少", 900),
    ("she", "设", 880),
    ("shei", "谁", 910),
    ("shen", "深", 860),
    ("shen", "身", 850),
    ("sheng", "生", 920),
    ("sheng", "声", 860),
    ("shi", "是", 1000),
    ("shi", "时", 940),
    ("shi", "十", 910),
    ("shi", "事", 900),
    ("shi", "使", 880),
    ("shi", "市", 870),
    ("shi", "实", 860),
    ("shi", "试", 850),
    ("shi", "视", 840),
    ("shi", "室", 830),
    ("shou", "手", 920),
    ("shou", "收", 890),
    ("shu", "数", 900),
    ("shu", "书", 880),
    ("shu", "输", 850),
    ("shuang", "双", 900),
    ("shui", "谁", 900),
    ("shui", "水", 880),
    ("shuo", "说", 960),
    ("si", "四", 900),
    ("si", "思", 860),
    ("song", "送", 880),
    ("su", "速", 860),
    ("suan", "算", 890),
    ("sui", "岁", 860),
    ("suo", "所", 920),
    ("ta", "他", 970),
    ("ta", "她", 940),
    ("ta", "它", 900),
    ("tai", "太", 940),
    ("tan", "谈", 850),
    ("tang", "堂", 800),
    ("tao", "套", 840),
    ("te", "特", 860),
    ("ti", "体", 890),
    ("ti", "提", 880),
    ("tian", "天", 940),
    ("tiao", "条", 880),
    ("ting", "听", 920),
    ("ting", "停", 870),
    ("tong", "同", 920),
    ("tong", "通", 900),
    ("tou", "头", 890),
    ("tu", "图", 880),
    ("tuan", "团", 830),
    ("tui", "退", 870),
    ("wai", "外", 900),
    ("wan", "完", 920),
    ("wan", "万", 880),
    ("wan", "玩", 870),
    ("wang", "网", 900),
    ("wang", "王", 860),
    ("wang", "忘", 850),
    ("wei", "为", 950),
    ("wei", "位", 900),
    ("wei", "微", 880),
    ("wen", "问", 930),
    ("wen", "文", 920),
    ("wo", "我", 1000),
    ("wu", "五", 890),
    ("wu", "无", 880),
    ("wu", "物", 850),
    ("xi", "系", 880),
    ("xi", "西", 860),
    ("xi", "喜", 850),
    ("xia", "下", 950),
    ("xian", "先", 930),
    ("xian", "现", 920),
    ("xian", "线", 870),
    ("xiang", "想", 960),
    ("xiang", "向", 900),
    ("xiao", "小", 950),
    ("xiao", "笑", 880),
    ("xie", "写", 920),
    ("xie", "些", 900),
    ("xie", "谢", 890),
    ("xin", "新", 930),
    ("xin", "心", 910),
    ("xin", "信", 880),
    ("xing", "行", 920),
    ("xing", "星", 850),
    ("xing", "形", 830),
    ("xiong", "雄", 860),
    ("xiong", "熊", 830),
    ("xu", "需", 880),
    ("xuan", "选", 890),
    ("xue", "学", 910),
    ("ya", "呀", 900),
    ("yan", "眼", 870),
    ("yan", "言", 860),
    ("yang", "样", 920),
    ("yao", "要", 970),
    ("ye", "也", 960),
    ("ye", "页", 870),
    ("yi", "一", 990),
    ("yi", "以", 940),
    ("yi", "已", 910),
    ("yi", "意", 880),
    ("yin", "音", 880),
    ("yin", "因", 870),
    ("ying", "应", 900),
    ("ying", "英", 860),
    ("yong", "用", 960),
    ("you", "有", 980),
    ("you", "又", 920),
    ("you", "右", 860),
    ("yu", "与", 910),
    ("yu", "于", 900),
    ("yu", "语", 870),
    ("yuan", "元", 870),
    ("yuan", "原", 860),
    ("yue", "月", 900),
    ("yue", "越", 870),
    ("yun", "云", 860),
    ("yun", "运", 850),
    ("zai", "在", 990),
    ("zai", "再", 930),
    ("zan", "咱", 840),
    ("zao", "早", 900),
    ("ze", "则", 860),
    ("zen", "怎", 880),
    ("zeng", "增", 850),
    ("zhan", "站", 870),
    ("zhang", "张", 890),
    ("zhao", "找", 920),
    ("zhe", "这", 980),
    ("zhe", "着", 910),
    ("zhen", "真", 930),
    ("zheng", "正", 920),
    ("zhi", "只", 930),
    ("zhi", "之", 900),
    ("zhi", "知", 890),
    ("zhong", "中", 960),
    ("zhong", "重", 900),
    ("zhong", "种", 880),
    ("zhou", "周", 880),
    ("zhu", "主", 900),
    ("zhu", "住", 880),
    ("zhuan", "转", 870),
    ("zhuang", "装", 870),
    ("zhun", "准", 870),
    ("zi", "字", 930),
    ("zi", "自", 910),
    ("zong", "总", 890),
    ("zou", "走", 910),
    ("zu", "组", 860),
    ("zui", "最", 950),
    ("zuo", "做", 940),
    ("zuo", "作", 910),
    ("zuo", "坐", 860),
    ("zuo", "左", 850),
];
