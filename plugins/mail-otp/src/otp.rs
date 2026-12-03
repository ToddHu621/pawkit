//! 纯平台无关的 HTML 清洗、隐藏干扰串剔除与加权防误判验证码提取器。

use regex::Regex;
use std::sync::OnceLock;

pub const OTP_THRESHOLD: i32 = 65;

// ======================= 加权防误判验证码提取器 =======================

fn strong_kw() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)[验驗][证證][码碼]|校[验驗][码碼]|[确確][认認][码碼]|[动動][态態](?:密)?[码碼]|安全[码碼]|登[录錄入][码碼]|激活[码碼]|",
            r"(?:[验驗][证證]|安全|登[录錄入]|一次性)代[码碼]|",
            r"一次性(?:密[码碼]|口令)|otp|one[-\s]?time\s+(?:code|password|passcode)|",
            r"verification\s+code|security\s+code|auth(?:entication)?\s+code|passcode|\bcode\b|認証コード"
        ))
        .expect("strong otp regex")
    })
}

fn weak_kw() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(
            r"(?i)登[录錄入陆陸]|[验驗][证證]|校[验驗]|身份|[确確][认認]|安全|sign[-\s]?in|log[-\s]?in|verify|confirm",
        )
        .expect("weak otp regex")
    })
}

fn candidate_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?:[A-Za-z]{1,3}-)?(?:\d{3,4}[- ]\d{3,4}|\d{4,8}|[A-Za-z0-9]{5,8})")
            .expect("candidate otp regex")
    })
}

fn clock_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\d{1,2}:\d{2}").expect("clock regex"))
}

const ORDER_WORDS: &[&str] = &[
    "订单", "单号", "快递", "运单", "物流", "包裹", "编号", "序号", "发票", "金额", "合计",
    "实付", "应付", "电话", "手机号", "会议号", "尾号", "邮编", "order", "invoice", "amount", "phone",
];
const MONEY_WORDS: &[&str] = &["¥", "￥", "$", "€", "元", "价格", "金额", "合计", "实付", "应付"];
const PROMO_WORDS: &[&str] = &["优惠", "折扣", "促销", "满减", "红包", "coupon", "promo", "discount"];
const EXPIRE_WORDS: &[&str] = &["有效", "过期", "失效", "expire", "valid", "minutes", "分钟", "小时内"];

fn normalize_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' | '\u{2060}' => continue,
            '\u{3000}' => out.push(' '),
            '\u{ff01}'..='\u{ff5e}' => out.push(char::from_u32(c as u32 - 0xfee0).unwrap_or(c)),
            _ => out.push(c),
        }
    }
    out
}

fn chars_before(s: &str, byte_idx: usize, n: usize) -> String {
    let mut v: Vec<char> = s[..byte_idx].chars().rev().take(n).collect();
    v.reverse();
    v.into_iter().collect()
}

fn chars_after(s: &str, byte_idx: usize, n: usize) -> String {
    s[byte_idx..].chars().take(n).collect()
}

fn contains_any(hay: &str, words: &[&str]) -> bool {
    let low = hay.to_ascii_lowercase();
    words.iter().any(|w| low.contains(w))
}

fn strip_hidden_html_blocks(html: &str) -> std::borrow::Cow<'_, str> {
    static HIDDEN: OnceLock<Regex> = OnceLock::new();
    let re = HIDDEN.get_or_init(|| {
        Regex::new(
            r#"(?is)<(?:span|div|p|td|font)\b[^>]*style\s*=\s*["'][^"']*(?:display\s*:\s*none|visibility\s*:\s*hidden|font-size\s*:\s*0(?:px|pt|em|%|;|\s|["']))[^"']*["'][^>]*>.*?</(?:span|div|p|td|font)>"#,
        )
        .unwrap()
    });
    re.replace_all(html, " ")
}

fn decode_html_entities(text: &str) -> String {
    static NUM_ENT: OnceLock<Regex> = OnceLock::new();
    let base = text
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'");
    let re = NUM_ENT.get_or_init(|| Regex::new(r"&#(?:([xX][0-9a-fA-F]{1,6})|(\d{1,7}));").unwrap());
    re.replace_all(&base, |caps: &regex::Captures<'_>| {
        let code = if let Some(hex) = caps.get(1) {
            u32::from_str_radix(&hex.as_str()[1..], 16).ok()
        } else {
            caps.get(2).and_then(|d| d.as_str().parse::<u32>().ok())
        };
        code.and_then(char::from_u32)
            .map(|c| c.to_string())
            .unwrap_or_default()
    })
    .into_owned()
}

fn collapse_plain_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(8192));
    let mut prev_blank = true;
    for raw_line in text.split('\n') {
        let mut line = String::new();
        let mut in_space = false;
        for c in raw_line.trim_end_matches('\r').chars() {
            if c == ' ' || c == '\t' || c == '\u{00a0}' || c == '\u{3000}' {
                if !line.is_empty() && !in_space {
                    line.push(' ');
                    in_space = true;
                }
            } else {
                line.push(c);
                in_space = false;
            }
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            if !prev_blank {
                out.push('\n');
                prev_blank = true;
            }
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed);
            prev_blank = false;
        }
    }
    while out.ends_with('\n') {
        out.pop();
    }
    out
}

pub fn html_to_plain(html: &str) -> String {
    static SCRIPT: OnceLock<Regex> = OnceLock::new();
    static BREAK: OnceLock<Regex> = OnceLock::new();
    static TAGS: OnceLock<Regex> = OnceLock::new();
    let script = SCRIPT.get_or_init(|| {
        Regex::new(r"(?is)<(?:script|style)[^>]*>.*?</(?:script|style)>").unwrap()
    });
    let br = BREAK
        .get_or_init(|| Regex::new(r"(?i)<br\s*/?>|</p>|</div>|</tr>|</li>|</h[1-6]>").unwrap());
    let tags = TAGS.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());

    let visible = strip_hidden_html_blocks(html);
    let step1 = script.replace_all(&visible, " ");
    let step2 = br.replace_all(&step1, "\n");
    let step3 = tags.replace_all(&step2, " ");
    let decoded = decode_html_entities(&step3);
    collapse_plain_whitespace(&decoded)
}

pub fn extract_emphasized_html(html: &str) -> Vec<String> {
    static EMPH: OnceLock<Regex> = OnceLock::new();
    let re = EMPH.get_or_init(|| {
        Regex::new(r"(?is)<(?:strong|b|em|code|h[1-4])[^>]*>(.*?)</(?:strong|b|em|code|h[1-4])>")
            .unwrap()
    });
    let visible = strip_hidden_html_blocks(html);
    re.captures_iter(&visible)
        .filter_map(|c| c.get(1).map(|m| html_to_plain(m.as_str()).trim().to_string()))
        .filter(|s| !s.is_empty() && s.len() <= 24)
        .take(16)
        .collect()
}

pub fn extract_otp(subject: &str, body: &str, emphasized: &[String]) -> Option<String> {
    let subj = normalize_text(subject);
    let body_norm: String = normalize_text(body).chars().take(6000).collect();
    let hay = format!("{subj}\n{body_norm}");
    let subj_chars = subj.chars().count() + 1;
    let emph: Vec<String> = emphasized.iter().map(|e| normalize_text(e)).collect();

    let mut best: Option<(i32, usize, String)> = None;
    for m in candidate_re().find_iter(&hay) {
        let prev = hay[..m.start()].chars().next_back();
        let next = hay[m.end()..].chars().next();
        if prev.is_some_and(|c| c.is_ascii_alphanumeric())
            || next.is_some_and(|c| c.is_ascii_alphanumeric())
        {
            continue;
        }
        let cand = m.as_str().to_string();
        let core: String = cand.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let digits = core.chars().filter(|c| c.is_ascii_digit()).count();
        let letters = core.chars().filter(|c| c.is_ascii_alphabetic()).count();
        if digits == 0 {
            continue;
        }
        let len = core.len();
        let separated = cand.contains('-') || cand.contains(' ');
        let mut score = if letters > 0 {
            if len < 5 {
                continue;
            }
            if len == 6 {
                20
            } else {
                15
            }
        } else {
            match len {
                6 => {
                    if separated {
                        28
                    } else {
                        30
                    }
                }
                7 | 8 => 19,
                5 => 20,
                4 => 25,
                _ => continue,
            }
        };

        let token = {
            let l = hay[..m.start()]
                .char_indices()
                .rev()
                .find(|(_, c)| c.is_whitespace())
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            let r = hay[m.end()..]
                .find(char::is_whitespace)
                .map(|i| m.end() + i)
                .unwrap_or(hay.len());
            &hay[l..r]
        };
        let tl = token.to_ascii_lowercase();
        if tl.contains("http") || tl.contains("www.") || token.contains('/') || token.contains('@')
        {
            continue;
        }

        let b40 = chars_before(&hay, m.start(), 40);
        let b200 = chars_before(&hay, m.start(), 200);
        let a40 = chars_after(&hay, m.end(), 40);
        let near6 = format!(
            "{}{}",
            chars_before(&hay, m.start(), 6),
            chars_after(&hay, m.end(), 6)
        );
        if contains_any(&near6, &["年", "月", "日", "有效期至"])
            || clock_re().is_match(&near6)
            || contains_any(&near6, MONEY_WORDS)
        {
            continue;
        }
        if contains_any(&chars_before(&hay, m.start(), 20), ORDER_WORDS)
            || contains_any(&chars_after(&hay, m.end(), 8), ORDER_WORDS)
        {
            continue;
        }
        if len == 4 && letters == 0 {
            if let Ok(yr) = core.parse::<u32>() {
                if (1900..=2100).contains(&yr) {
                    score -= 45;
                }
            }
        }

        let strong_before = strong_kw().is_match(&b40);
        if strong_before {
            score += 40;
        } else if strong_kw().is_match(&b200) {
            score += 22;
        } else if weak_kw().is_match(&chars_before(&hay, m.start(), 60)) {
            score += 15;
        }
        if strong_kw().is_match(&a40) {
            score += 28;
        }

        let line_s = hay[..m.start()].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_e = hay[m.start()..]
            .find('\n')
            .map(|i| m.start() + i)
            .unwrap_or(hay.len());
        let own_line = hay[line_s..line_e]
            .trim()
            .trim_end_matches(['。', '，', '.', ',', '！', '!'])
            .trim()
            == cand;
        let colon = hay[..m.start()].trim_end().ends_with([':', '：']);
        let char_pos = hay[..m.start()].chars().count();
        let in_subj = char_pos < subj_chars;
        let is_emph = emph.iter().any(|e| e.contains(&cand));

        if letters > 0 && !(own_line || colon || in_subj || is_emph) {
            continue;
        }
        if own_line {
            score += 15;
        }
        if colon {
            score += 10;
        }
        if in_subj {
            score += 15;
        }
        if is_emph {
            score += 25;
        }
        if contains_any(&a40, EXPIRE_WORDS) || contains_any(&b40, EXPIRE_WORDS) {
            score += 5;
        }
        if contains_any(
            &format!(
                "{}{}",
                chars_before(&hay, m.start(), 40),
                chars_after(&hay, m.end(), 40)
            ),
            PROMO_WORDS,
        ) {
            score -= 30;
        }

        let has_strong_signal =
            strong_before || strong_kw().is_match(&a40) || in_subj || is_emph || own_line || colon;
        if !has_strong_signal || score < OTP_THRESHOLD {
            continue;
        }

        let replace = match &best {
            None => true,
            Some((best_s, best_p, _)) => score > *best_s || (score == *best_s && char_pos < *best_p),
        };
        if replace {
            best = Some((score, char_pos, cand));
        }
    }

    best.map(|(_, _, c)| c)
}
