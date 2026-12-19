//! 抽出した言葉（日付・種別・議題・組織）が、本文のどこにあるかを探す。
//! 全角と半角、空白や改行の違いは無視する。日付は書き方（年月日・区切り記号・令和）が違っても拾う。

use std::ops::Range;

/// 探す言葉。番号は下のチップと同じ（0=日付、1=種別、2=議題、3=組織・名称）
#[derive(Default, Clone)]
pub struct Keys {
    date: Option<(u32, u32, Option<u32>)>,
    words: Vec<(String, usize)>,
}

fn fold(c: char) -> char {
    let c = match c {
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        _ => c,
    };
    c.to_ascii_lowercase()
}

impl Keys {
    /// date は YYYYMMDD か YYYYMM
    pub fn new(date: &str, kind: &str, subject: &str, org: &str) -> Self {
        let digits: String = date.chars().filter(char::is_ascii_digit).collect();
        let part = |r: Range<usize>| digits.get(r).and_then(|s| s.parse::<u32>().ok());
        let date = match digits.len() {
            8 => part(0..4).zip(part(4..6)).map(|(y, m)| (y, m, part(6..8))),
            6 => part(0..4).zip(part(4..6)).map(|(y, m)| (y, m, None)),
            _ => None,
        };
        let mut words = Vec::new();
        let mut add = |word: &str, n: usize| {
            let word: String = word.chars().filter(|c| !c.is_whitespace()).map(fold).collect();
            // 1文字は、どこにでも当たるので探さない
            if word.chars().count() >= 2 {
                words.push((word, n));
            }
        };
        add(kind, 1);
        add(subject, 2);
        add(org, 3);
        // 「株式会社」を省いて書かれている場所にも当てる
        for affix in ["株式会社", "有限会社", "合同会社", "(株)", "㈱"] {
            let short = org.replace(affix, "");
            if short != org {
                add(&short, 3);
            }
        }
        Self { date, words }
    }

    /// 前から順で重ならない範囲と、チップの番号
    pub fn find(&self, text: &str) -> Vec<(Range<usize>, usize)> {
        if self.date.is_none() && self.words.is_empty() {
            return Vec::new();
        }
        // 空白を除いて揃えた文字と、元の位置
        let chars: Vec<(char, usize, usize)> = text.char_indices().filter(|(_, c)| !c.is_whitespace()).map(|(i, c)| (fold(c), i, i + c.len_utf8())).collect();
        let mut found: Vec<(usize, usize, usize)> = Vec::new();
        for (word, n) in &self.words {
            let word: Vec<char> = word.chars().collect();
            for (at, window) in chars.windows(word.len()).enumerate() {
                if window.iter().zip(&word).all(|(a, b)| a.0 == *b) {
                    found.push((at, at + word.len(), *n));
                }
            }
        }
        if let Some(date) = self.date {
            for at in 0..chars.len() {
                if let Some(end) = date_at(&chars, at, date) {
                    found.push((at, end, 0));
                }
            }
        }
        // 前から、同じ場所なら長い方
        found.sort_by_key(|&(start, end, _)| (start, usize::MAX - end));
        let mut out = Vec::new();
        let mut next = 0;
        for (start, end, n) in found {
            if start >= next {
                out.push((chars[start].1..chars[end - 1].2, n));
                next = end;
            }
        }
        out
    }
}

/// ページの上の文字の位置。画像に重ねて色を敷くために使う
#[derive(Default)]
pub struct Layout {
    text: String,
    /// (text の中の開始位置, [左, 上, 幅, 高さ])。位置はページに対する割合
    glyphs: Vec<(usize, [f32; 4])>,
}

impl Layout {
    pub fn push(&mut self, ch: &str, rect: [f32; 4]) {
        if !ch.is_empty() {
            self.glyphs.push((self.text.len(), rect));
            self.text.push_str(ch);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// 色を敷く四角（行ごとにまとめる）と、チップの番号
    pub fn boxes(&self, keys: &Keys) -> Vec<([f32; 4], usize)> {
        let mut out: Vec<([f32; 4], usize)> = Vec::new();
        for (range, n) in keys.find(&self.text) {
            let first = self.glyphs.partition_point(|g| g.0 < range.start);
            let mut current: Option<[f32; 4]> = None;
            for &(_, [x, y, w, h]) in self.glyphs[first..].iter().take_while(|g| g.0 < range.end) {
                current = Some(match current {
                    // 同じ行で、すぐ隣なら1つにする
                    Some([cx, cy, cw, ch]) if (y - cy).abs() < ch * 0.5 && x >= cx - w && x - (cx + cw) < h => {
                        let right = (cx + cw).max(x + w);
                        [cx.min(x), cy.min(y), right - cx.min(x), ch.max(h)]
                    }
                    Some(done) => {
                        out.push((done, n));
                        [x, y, w, h]
                    }
                    None => [x, y, w, h],
                });
            }
            out.extend(current.map(|r| (r, n)));
        }
        out
    }
}

/// at から数字を読む。(値, 次の位置)
fn number(chars: &[(char, usize, usize)], at: usize, max: usize) -> Option<(u32, usize)> {
    let digits: String = chars[at.min(chars.len())..].iter().take(max).map(|c| c.0).take_while(char::is_ascii_digit).collect();
    digits.parse().ok().map(|v| (v, at + digits.len()))
}

fn date_at(chars: &[(char, usize, usize)], at: usize, (year, month, day): (u32, u32, Option<u32>)) -> Option<usize> {
    let ch = |i: usize| chars.get(i).map(|c| c.0);
    // 数字の途中からは読まない
    if at > 0 && ch(at - 1).is_some_and(|c| c.is_ascii_digit()) && ch(at).is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    let separator = |i: usize| matches!(ch(i), Some('年' | '月' | '/' | '-' | '.'));
    let after_year = if ch(at) == Some('令') && ch(at + 1) == Some('和') {
        let (n, next) = if ch(at + 2) == Some('元') { (1, at + 3) } else { number(chars, at + 2, 2)? };
        (n + 2018 == year).then_some(next)?
    } else {
        // 8桁・6桁の続き書き
        let run = chars[at..].iter().take(9).take_while(|c| c.0.is_ascii_digit()).count();
        let joined = match day {
            Some(d) => format!("{year:04}{month:02}{d:02}"),
            None => format!("{year:04}{month:02}"),
        };
        if run == joined.len() && chars[at..at + run].iter().map(|c| c.0).eq(joined.chars()) {
            return Some(at + run);
        }
        let (n, next) = number(chars, at, 4)?;
        (n == year && next == at + 4).then_some(next)?
    };
    if !separator(after_year) {
        return None;
    }
    let (m, after_month) = number(chars, after_year + 1, 2)?;
    if m != month {
        return None;
    }
    match day {
        Some(day) => {
            if !separator(after_month) {
                return None;
            }
            let (d, end) = number(chars, after_month + 1, 2)?;
            (d == day).then(|| if ch(end) == Some('日') { end + 1 } else { end })
        }
        None => Some(if ch(after_month) == Some('月') { after_month + 1 } else { after_month }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits<'a>(keys: &Keys, text: &'a str) -> Vec<(&'a str, usize)> {
        keys.find(text).into_iter().map(|(r, n)| (&text[r], n)).collect()
    }

    #[test]
    fn finds_dates_however_written() {
        let keys = Keys::new("20261105", "", "", "");
        for s in ["2026年11月5日", "2026/11/05", "2026-11-5", "令和8年11月5日", "２０２６年１１月５日", "20261105", "2026 年 11 月 5 日"] {
            assert_eq!(hits(&keys, &format!("発行日: {s} 御中")), [(s, 0)], "{s}");
        }
        assert!(hits(&keys, "2026年11月15日 120261105 2025/11/05").is_empty());
        assert_eq!(hits(&Keys::new("202611", "", "", ""), "2026年11月分"), [("2026年11月", 0)]);
    }

    #[test]
    fn boxes_follow_the_lines() {
        let mut page = Layout::default();
        for (i, c) in "領収書".chars().enumerate() {
            page.push(&c.to_string(), [0.1 + 0.1 * i as f32, 0.2, 0.1, 0.05]);
        }
        for (i, c) in "領収".chars().enumerate() {
            page.push(&c.to_string(), [0.1 + 0.1 * i as f32, 0.8, 0.1, 0.05]);
        }
        page.push("書", [0.1, 0.9, 0.1, 0.05]);
        let found = page.boxes(&Keys::new("", "領収書", "", ""));
        // 1行の語は1つの四角、行をまたぐ語は2つ
        assert_eq!(found.len(), 3);
        assert!((found[0].0[2] - 0.3).abs() < 1e-5 && found[0].1 == 1);
    }

    #[test]
    fn finds_words_with_their_chip() {
        let keys = Keys::new("", "領収書", "事務用品代", "株式会社あおば商事");
        let text = "領収書\nあおば商事 御中\n株式会社 あおば商事\n事務用品代";
        assert_eq!(hits(&keys, text), [("領収書", 1), ("あおば商事", 3), ("株式会社 あおば商事", 3), ("事務用品代", 2)]);
        assert!(Keys::new("", "書", "", "").find("書類").is_empty());
    }
}
