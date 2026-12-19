//! モデルを使わない確認：裏取り、機密の検出、元のファイル名の活用。
//! 考え方は Seiton-core（MIT）の evidence / rules から取り、依存を増やさないように書き直した。

use crate::naming::{Candidate, Fields, normalize_date};

/// これより短い本文（画像・スキャン PDF など）は照合しない
const MIN_TEXT: usize = 20;
/// 本文で確かめられなかった案は、この分だけ確度を下げる
const PENALTY: u8 = 20;

/// 全角英数記号を半角に、英字を小文字にする
fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c as u32 {
            o @ 0xFF01..=0xFF5E => char::from_u32(o - 0xFEE0).unwrap_or(c),
            0x3000 => ' ',
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// 空白と会社の形を除いて比べる
fn squash(s: &str) -> String {
    let mut out: String = fold(s).chars().filter(|c| !c.is_whitespace()).collect();
    for form in ["株式会社", "有限会社", "合同会社", "(株)", "(有)", "㈱", "㈲"] {
        out = out.replace(form, "");
    }
    out
}

/// 文章に書かれている日付（YYYYMMDD か YYYYMM）。西暦・令和・平成、区切りは - / . 年月
pub fn dates_in(text: &str) -> Vec<String> {
    let cs: Vec<char> = fold(text).chars().collect();
    let digits = |at: &mut usize| {
        let start = *at;
        while cs.get(*at).is_some_and(char::is_ascii_digit) {
            *at += 1;
        }
        cs[start..*at].iter().collect::<String>()
    };
    let spaces = |at: &mut usize| {
        while cs.get(*at) == Some(&' ') {
            *at += 1;
        }
    };
    let valid = |y: u32, m: u32, d: Option<u32>| (1900..2100).contains(&y) && (1..=12).contains(&m) && d.is_none_or(|d| (1..=31).contains(&d));
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if !cs[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut at = i;
        let first = digits(&mut at);
        let end_of_first = at;
        // 8桁の詰めた形
        if first.len() == 8 {
            let n = |a: usize, b: usize| first[a..b].parse::<u32>().unwrap_or(0);
            if valid(n(0, 4), n(4, 6), Some(n(6, 8))) {
                out.push(first.clone());
            }
        }
        // 元号：直前の文字で判断する
        let before: String = cs[..i].iter().rev().filter(|c| !c.is_whitespace()).take(2).collect::<Vec<_>>().into_iter().rev().collect();
        let era = if before == "令和" || before.ends_with('r') && first.len() <= 2 {
            Some(2018)
        } else if before == "平成" || before.ends_with('h') && first.len() <= 2 {
            Some(1988)
        } else {
            None
        };
        let year = match (first.len(), era) {
            (4, _) => first.parse().ok(),
            (1 | 2, Some(base)) => first.parse::<u32>().ok().map(|n| base + n),
            _ => None,
        };
        if let Some(y) = year {
            spaces(&mut at);
            if cs.get(at).is_some_and(|c| matches!(c, '-' | '/' | '.' | '年')) {
                at += 1;
                spaces(&mut at);
                let m: u32 = digits(&mut at).parse().unwrap_or(0);
                spaces(&mut at);
                let mut day = None;
                if cs.get(at).is_some_and(|c| matches!(c, '-' | '/' | '.' | '月')) {
                    at += 1;
                    spaces(&mut at);
                    day = digits(&mut at).parse::<u32>().ok();
                }
                if valid(y, m, day) {
                    out.push(match day {
                        Some(d) => format!("{y:04}{m:02}{d:02}"),
                        None => format!("{y:04}{m:02}"),
                    });
                }
            }
        }
        i = end_of_first;
    }
    out
}

/// 元のファイル名にある日付（中身にも撮影日にもないときに使う）
pub fn date_from_name(stem: &str) -> Option<String> {
    dates_in(stem).into_iter().find(|d| d.len() == 8)
}

/// ブラウザや Windows が付ける「(1)」「 - コピー」を除く
pub fn clean_stem(stem: &str) -> String {
    let mut s = stem.trim();
    loop {
        let before = s;
        for suffix in [" - コピー", " - Copy", "のコピー", " のコピー"] {
            s = s.strip_suffix(suffix).unwrap_or(s).trim_end();
        }
        // " (12)" の形。かっこの前に空白があるものだけ（年などを消さないように3桁まで）
        for (open, close) in [(" (", ")"), ("（", "）")] {
            if let Some(body) = s.strip_suffix(close) {
                if let Some(at) = body.rfind(open) {
                    let n = &body[at + open.len()..];
                    if (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) {
                        s = body[..at].trim_end();
                    }
                }
            }
        }
        if s == before || s.is_empty() {
            break;
        }
    }
    if s.is_empty() { stem.to_string() } else { s.to_string() }
}

/// 案の日付と組織名が、本文（と元の名前）に実在するかを確かめる。なければ確度を下げて知らせる
pub fn verify(fields: &Fields, candidates: &mut [Candidate], stem: &str, text: &str) {
    if text.trim().chars().count() < MIN_TEXT {
        return;
    }
    let all = format!("{stem}\n{text}");
    let date = normalize_date(&fields.date);
    let date_missing = !date.is_empty() && !fields.date_from_exif && !dates_in(&all).iter().any(|d| d.starts_with(&date)) && {
        // 年を省いた「11月5日」は認める
        let md = (date.len() == 8).then(|| format!("{}月{}日", date[4..6].trim_start_matches('0'), date[6..].trim_start_matches('0')));
        !md.is_some_and(|md| squash(&all).contains(&md))
    };
    let org = squash(&fields.org);
    let org_missing = !org.is_empty() && !squash(&all).contains(&org);
    let hyphen = if date.len() == 8 { format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..]) } else { date.clone() };
    for c in candidates {
        let mut missing = Vec::new();
        if date_missing && (c.stem.contains(&date) || c.stem.contains(&hyphen)) {
            missing.push("日付");
        }
        if org_missing && c.stem.contains(fields.org.trim()) {
            missing.push("組織名");
        }
        if !missing.is_empty() {
            c.score = c.score.saturating_sub(PENALTY);
            c.note = format!("{}　⚠ {}が本文にありません", c.note, missing.join("と"));
        }
    }
}

/// カード番号の検査式（Luhn）
fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits.iter().rev().enumerate().map(|(i, &d)| if i % 2 == 1 { if d > 4 { d * 2 - 9 } else { d * 2 } } else { d }).sum();
    sum % 10 == 0
}

/// 数字のまとまり（途中の1つの空白・ハイフンは区切りとして飛ばす）
fn digit_runs(text: &str) -> Vec<Vec<u32>> {
    let cs: Vec<char> = fold(text).chars().collect();
    let mut runs = Vec::new();
    let mut run: Vec<u32> = Vec::new();
    for (i, &c) in cs.iter().enumerate() {
        if let Some(d) = c.to_digit(10) {
            run.push(d);
        } else if !(matches!(c, ' ' | '-') && !run.is_empty() && cs.get(i + 1).is_some_and(char::is_ascii_digit)) && !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

/// 外に送る前に止めたい内容があれば、その理由
pub fn sensitive(text: &str) -> Option<&'static str> {
    let runs = digit_runs(text);
    let card = runs.iter().any(|d| {
        (14..=16).contains(&d.len()) && (3..=6).contains(&d[0]) && d.iter().collect::<std::collections::HashSet<_>>().len() > 4 && luhn(d)
    });
    if card {
        return Some("カード番号らしい数字");
    }
    let t = squash(text);
    if t.contains("privatekey-----") {
        return Some("秘密鍵");
    }
    if ["暗証番号", "パスワード:", "password:", "passwd:"].iter().any(|w| t.contains(w)) {
        return Some("パスワードや暗証番号らしい記述");
    }
    if (t.contains("マイナンバー") || t.contains("個人番号")) && runs.iter().any(|d| d.len() == 12) {
        return Some("マイナンバーらしい数字");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_dates_in_various_forms() {
        assert_eq!(dates_in("発行日 2026年11月5日"), ["20261105"]);
        assert_eq!(dates_in("令和8年 11月 5日 / Ｒ8.11.5"), ["20261105", "20261105"]);
        assert_eq!(dates_in("平成30/4/1、2026-11"), ["20180401", "202611"]);
        assert_eq!(dates_in("scan_20261105_01"), ["20261105"]);
        assert!(dates_in("電話 03-1234-5678、合計 12,800円").is_empty());
    }

    #[test]
    fn cleans_copy_suffixes_only() {
        assert_eq!(clean_stem("請求書 (1)"), "請求書");
        assert_eq!(clean_stem("請求書 - コピー (2)"), "請求書");
        assert_eq!(clean_stem("決算 (2025)"), "決算 (2025)");
        assert_eq!(clean_stem("(1)"), "(1)");
    }

    #[test]
    fn lowers_the_score_when_not_in_the_text() {
        let fields = Fields { date: "20261105".into(), org: "あおば商事".into(), ..Default::default() };
        let cand = |stem: &str| Candidate { stem: stem.into(), note: "案".into(), score: 92 };
        let mut list = [cand("20261105_領収書"), cand("あおば商事_領収書")];
        verify(&fields, &mut list, "scan", "領収書　株式会社 あおば商事　事務用品代として　2026年10月1日");
        assert_eq!((list[0].score, list[1].score), (72, 92));
        assert!(list[0].note.contains("日付が本文にありません"));
        // 本文にあれば下げない。短すぎる本文は照合しない
        let mut list = [cand("20261105_領収書")];
        verify(&fields, &mut list, "scan", "令和8年11月5日　株式会社あおば商事　領収書");
        verify(&fields, &mut list, "scan", "短い");
        assert_eq!(list[0].score, 92);
    }

    #[test]
    fn detects_sensitive_text() {
        assert!(sensitive("カード番号 4111 1111 1111 1234").is_none());
        assert!(sensitive("番号 4539-1488-0343-6467").is_some());
        assert!(sensitive("パスワード： abc").is_some());
        assert!(sensitive("個人番号 1234 5678 9012").is_some());
        assert!(sensitive("注文番号 1234567890123456、合計 12,800円").is_none());
    }
}
