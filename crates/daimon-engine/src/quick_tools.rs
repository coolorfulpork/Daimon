// SPDX-License-Identifier: Apache-2.0
//! Quick inline tools for `=` expression calculator and `rq`/`sj` date/time snippets.

use crate::decoder::DecodedCandidate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDateTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

#[cfg(windows)]
pub fn current_local_time() -> LocalDateTime {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    LocalDateTime {
        year: st.wYear,
        month: st.wMonth,
        day: st.wDay,
        hour: st.wHour,
        minute: st.wMinute,
        second: st.wSecond,
    }
}

#[cfg(not(windows))]
pub fn current_local_time() -> LocalDateTime {
    LocalDateTime {
        year: 2027,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
    }
}

/// Evaluates a simple arithmetic expression with `+ - * / % ^`, parentheses, unary `+/-`,
/// and decimals. Rejects NaN, Inf, excessive nesting, or malformed syntax.
pub fn eval_calculator(raw: &str) -> Option<f64> {
    let expr = raw.strip_prefix('=').unwrap_or(raw).trim();
    if expr.is_empty() || expr.len() > 128 {
        return None;
    }
    let mut parser = Parser::new(expr.as_bytes());
    let val = parser.parse_expr(0)?;
    parser.skip_ws();
    if parser.pos != parser.src.len() || !val.is_finite() {
        return None;
    }
    // Normalize -0.0 to 0.0
    if val == 0.0 {
        Some(0.0)
    } else {
        Some(val)
    }
}

fn format_number(val: f64) -> String {
    if val == 0.0 {
        return "0".to_owned();
    }
    if val.abs() < 1e12 && (val - val.round()).abs() < 1e-10 {
        return format!("{:.0}", val.round());
    }
    let s = format!("{val:.8}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub fn decode_calculator(raw_preedit: &str) -> Vec<DecodedCandidate> {
    let expr = raw_preedit.strip_prefix('=').unwrap_or(raw_preedit).trim();
    if expr.is_empty() {
        return vec![DecodedCandidate {
            text: "=".to_owned(),
            matched_len: raw_preedit.len(),
            syllables: String::new(),
            compact_key: String::new(),
            score: 100,
            comment: Some("输入算式 如 =1+2*3".to_owned()),
            has_abbrev: false,
            is_typo: false,
        }];
    }
    match eval_calculator(raw_preedit) {
        Some(val) => {
            let num = format_number(val);
            let full = format!("{expr} = {num}");
            vec![
                DecodedCandidate {
                    text: num,
                    matched_len: raw_preedit.len(),
                    syllables: String::new(),
                    compact_key: String::new(),
                    score: 10_000,
                    comment: Some("计算".to_owned()),
                    has_abbrev: false,
                    is_typo: false,
                },
                DecodedCandidate {
                    text: full,
                    matched_len: raw_preedit.len(),
                    syllables: String::new(),
                    compact_key: String::new(),
                    score: 9_900,
                    comment: Some("算式".to_owned()),
                    has_abbrev: false,
                    is_typo: false,
                },
            ]
        }
        None => vec![DecodedCandidate {
            text: raw_preedit.to_owned(),
            matched_len: raw_preedit.len(),
            syllables: String::new(),
            compact_key: String::new(),
            score: 100,
            comment: Some("待完善算式".to_owned()),
            has_abbrev: false,
            is_typo: false,
        }],
    }
}

pub fn date_time_candidates(key: &str, matched_len: usize, dt: LocalDateTime) -> Vec<DecodedCandidate> {
    let make = |text: String, tag: &str, score: i32| DecodedCandidate {
        text,
        matched_len,
        syllables: String::new(),
        compact_key: String::new(),
        score,
        comment: Some(tag.to_owned()),
        has_abbrev: false,
        is_typo: false,
    };
    match key {
        "rq" => vec![
            make(format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day), "日期", 500),
            make(format!("{}年{}月{}日", dt.year, dt.month, dt.day), "日期", 490),
            make(format!("{:04}/{:02}/{:02}", dt.year, dt.month, dt.day), "日期", 480),
        ],
        "sj" => vec![
            make(format!("{:02}:{:02}", dt.hour, dt.minute), "时间", 500),
            make(format!("{:02}:{:02}:{:02}", dt.hour, dt.minute, dt.second), "时间", 490),
            make(
                format!("{:04}-{:02}-{:02} {:02}:{:02}", dt.year, dt.month, dt.day, dt.hour, dt.minute),
                "日期时间",
                480,
            ),
        ],
        _ => Vec::new(),
    }
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self { src, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.get(self.pos).copied()
    }

    fn parse_expr(&mut self, depth: u8) -> Option<f64> {
        if depth > 24 {
            return None;
        }
        let mut acc = self.parse_term(depth + 1)?;
        loop {
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    acc += self.parse_term(depth + 1)?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    acc -= self.parse_term(depth + 1)?;
                }
                _ => break,
            }
            if !acc.is_finite() {
                return None;
            }
        }
        Some(acc)
    }

    fn parse_term(&mut self, depth: u8) -> Option<f64> {
        if depth > 24 {
            return None;
        }
        let mut acc = self.parse_power(depth + 1)?;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    acc *= self.parse_power(depth + 1)?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.parse_power(depth + 1)?;
                    if rhs == 0.0 {
                        return None;
                    }
                    acc /= rhs;
                }
                Some(b'%') => {
                    self.pos += 1;
                    let rhs = self.parse_power(depth + 1)?;
                    if rhs == 0.0 {
                        return None;
                    }
                    acc %= rhs;
                }
                _ => break,
            }
            if !acc.is_finite() {
                return None;
            }
        }
        Some(acc)
    }

    fn parse_power(&mut self, depth: u8) -> Option<f64> {
        if depth > 24 {
            return None;
        }
        let base = self.parse_unary(depth + 1)?;
        if let Some(b'^') = self.peek() {
            self.pos += 1;
            let exp = self.parse_power(depth + 1)?;
            let res = base.powf(exp);
            if !res.is_finite() {
                return None;
            }
            Some(res)
        } else {
            Some(base)
        }
    }

    fn parse_unary(&mut self, depth: u8) -> Option<f64> {
        if depth > 24 {
            return None;
        }
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary(depth + 1)
            }
            Some(b'-') => {
                self.pos += 1;
                self.parse_unary(depth + 1).map(|v| -v)
            }
            _ => self.parse_primary(depth + 1),
        }
    }

    fn parse_primary(&mut self, depth: u8) -> Option<f64> {
        if depth > 24 {
            return None;
        }
        match self.peek()? {
            b'(' => {
                self.pos += 1;
                let v = self.parse_expr(depth + 1)?;
                if self.peek() != Some(b')') {
                    return None;
                }
                self.pos += 1;
                Some(v)
            }
            b'0'..=b'9' | b'.' => {
                let start = self.pos;
                let mut seen_dot = false;
                let mut seen_digit = false;
                while let Some(&b) = self.src.get(self.pos) {
                    if b.is_ascii_digit() {
                        seen_digit = true;
                        self.pos += 1;
                    } else if b == b'.' && !seen_dot {
                        seen_dot = true;
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if !seen_digit {
                    return None;
                }
                let s = std::str::from_utf8(&self.src[start..self.pos]).ok()?;
                let val = s.parse::<f64>().ok()?;
                val.is_finite().then_some(val)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculator_evaluates_precedence_parens_power_and_rejects_bad_input() {
        assert_eq!(eval_calculator("=1+2*3"), Some(7.0));
        assert_eq!(eval_calculator("=(1+2)*3"), Some(9.0));
        assert_eq!(eval_calculator("=2^10"), Some(1024.0));
        assert_eq!(eval_calculator("=-3.5+1.5"), Some(-2.0));
        assert_eq!(eval_calculator("=10%4"), Some(2.0));
        assert_eq!(eval_calculator("=10/0"), None);
        assert_eq!(eval_calculator("=1+"), None);
        let cands = decode_calculator("=12*12");
        assert_eq!(cands[0].text, "144");
        assert_eq!(cands[1].text, "12*12 = 144");
    }

    #[test]
    fn date_time_formats_rq_and_sj_cleanly() {
        let dt = LocalDateTime {
            year: 2027,
            month: 1,
            day: 5,
            hour: 9,
            minute: 7,
            second: 3,
        };
        let rq = date_time_candidates("rq", 2, dt);
        assert_eq!(rq[0].text, "2027-01-05");
        assert_eq!(rq[1].text, "2027年1月5日");
        assert_eq!(rq[2].text, "2027/01/05");
        let sj = date_time_candidates("sj", 2, dt);
        assert_eq!(sj[0].text, "09:07");
        assert_eq!(sj[1].text, "09:07:03");
        assert_eq!(sj[2].text, "2027-01-05 09:07");
    }
}
