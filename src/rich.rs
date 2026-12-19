//! プレビュー用の整形。Markdown と HTML は見出し・箇条書き・表などの並びにし、コードは色分けする。
//! 画面で中身を確かめるための簡易なもので、ブラウザーの表示の再現ではない。
//! スクリプトは実行せず、画像やスタイルは読み込まない。

use std::ops::Range;

/// 文字の飾り
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
    pub strike: bool,
}

#[derive(Default, Debug)]
pub struct Line {
    pub text: String,
    /// 重ならない、前から順の範囲
    pub spans: Vec<(Range<usize>, Style)>,
}

impl Line {
    fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        if style == Style::default() {
            return;
        }
        match self.spans.last_mut() {
            Some((range, last)) if range.end == start && *last == style => range.end = self.text.len(),
            _ => self.spans.push((start..self.text.len(), style)),
        }
    }
}

#[derive(Debug)]
pub enum Block {
    Heading(u8, Line),
    Paragraph(Line),
    Item { depth: usize, marker: String, line: Line },
    Quote(Line),
    Code { lang: String, text: String },
    Table(Vec<Vec<Line>>),
    Rule,
}

// ---- Markdown ----

fn inline(text: &str, style: Style, out: &mut Line, depth: u8) {
    let mut rest = text;
    let mut plain = String::new();
    'scan: while let Some(c) = rest.chars().next() {
        if c == '\\' {
            if let Some(next) = rest[1..].chars().next().filter(|n| n.is_ascii_punctuation()) {
                plain.push(next);
                rest = &rest[2..];
                continue;
            }
        }
        if c == '`' {
            if let Some(end) = rest[1..].find('`') {
                out.push(&std::mem::take(&mut plain), style);
                out.push(&rest[1..1 + end], Style { code: true, ..style });
                rest = &rest[end + 2..];
                continue;
            }
        }
        if depth < 4 {
            for (mark, apply) in [("**", 0), ("~~", 1), ("*", 2)] {
                let Some(body) = rest.strip_prefix(mark) else { continue };
                let Some(end) = body.find(mark).filter(|&e| e > 0 && !body.starts_with(' ')) else { continue };
                out.push(&std::mem::take(&mut plain), style);
                let inner = match apply {
                    0 => Style { bold: true, ..style },
                    1 => Style { strike: true, ..style },
                    _ => Style { italic: true, ..style },
                };
                inline(&body[..end], inner, out, depth + 1);
                rest = &body[end + mark.len()..];
                continue 'scan;
            }
            let image = rest.starts_with("![");
            if c == '[' || image {
                let body = &rest[if image { 2 } else { 1 }..];
                if let Some((label, after)) = body.split_once("](") {
                    if let Some(end) = after.find(')').filter(|_| !label.contains('\n')) {
                        out.push(&std::mem::take(&mut plain), style);
                        if image {
                            out.push(&format!("［画像: {label}］"), style);
                        } else {
                            inline(label, Style { link: true, ..style }, out, depth + 1);
                        }
                        rest = &after[end + 1..];
                        continue;
                    }
                }
            }
        }
        plain.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out.push(&plain, style);
}

fn line_of(text: &str) -> Line {
    let mut line = Line::default();
    inline(text, Style::default(), &mut line, 0);
    line
}

fn list_marker(s: &str) -> Option<(String, &str)> {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| s.strip_prefix(m)) {
        return Some(match rest.split_at_checked(4) {
            Some(("[ ] ", t)) => ("☐".into(), t),
            Some(("[x] " | "[X] ", t)) => ("☑".into(), t),
            _ => ("•".into(), rest),
        });
    }
    let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits > 4 {
        return None;
    }
    s[digits..].strip_prefix(". ").or_else(|| s[digits..].strip_prefix(") ")).map(|rest| (format!("{}.", &s[..digits]), rest))
}

fn table_cells(s: &str) -> Vec<Line> {
    s.trim().trim_matches('|').split('|').map(|c| line_of(c.trim())).collect()
}

fn is_table_divider(s: &str) -> bool {
    let s = s.trim();
    s.contains('-') && s.contains('|') && s.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

pub fn markdown(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut para = String::new();
    let flush = |para: &mut String, blocks: &mut Vec<Block>| {
        if !para.is_empty() {
            blocks.push(Block::Paragraph(line_of(&std::mem::take(para))));
        }
    };
    let mut i = 0;
    while i < lines.len() {
        let raw = lines[i];
        let s = raw.trim_start();
        let indent = raw.len() - s.len();
        let level = s.len() - s.trim_start_matches('#').len();
        if let Some(fence) = ["```", "~~~"].iter().find(|f| s.starts_with(**f)) {
            flush(&mut para, &mut blocks);
            let lang = s[3..].trim().to_string();
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                code.push(lines[i]);
                i += 1;
            }
            blocks.push(Block::Code { lang, text: code.join("\n") });
        } else if s.is_empty() {
            flush(&mut para, &mut blocks);
        } else if (1..=6).contains(&level) && s[level..].starts_with(' ') {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Heading(level as u8, line_of(s[level..].trim().trim_end_matches('#').trim_end())));
        } else if s.len() >= 3 && ['-', '*', '_'].iter().any(|&m| s.chars().all(|c| c == m || c == ' ') && s.matches(m).count() >= 3) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Rule);
        } else if s.contains('|') && lines.get(i + 1).is_some_and(|n| is_table_divider(n)) {
            flush(&mut para, &mut blocks);
            let mut rows = vec![table_cells(s)];
            i += 2;
            while i < lines.len() && lines[i].contains('|') {
                rows.push(table_cells(lines[i]));
                i += 1;
            }
            blocks.push(Block::Table(rows));
            continue;
        } else if let Some(quote) = s.strip_prefix('>') {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Quote(line_of(quote.trim_start())));
        } else if let Some((marker, rest)) = list_marker(s) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Item { depth: (indent / 2).min(5), marker, line: line_of(rest) });
        } else {
            if !para.is_empty() {
                // 日本語どうしの改行には空白を入れない
                let ascii = para.chars().next_back().is_some_and(|c| c.is_ascii()) && s.starts_with(|c: char| c.is_ascii());
                if ascii {
                    para.push(' ');
                }
            }
            para.push_str(s.trim_end());
        }
        i += 1;
    }
    flush(&mut para, &mut blocks);
    blocks
}

// ---- HTML ----

fn entities(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest.find(';').filter(|&e| e <= 10).and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "copy" => Some('©'),
                "yen" => Some('¥'),
                "hellip" => Some('…'),
                "mdash" => Some('—'),
                _ => name.strip_prefix('#').and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => n.parse().ok(),
                })
                .and_then(char::from_u32),
            };
            c.map(|c| (c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[derive(Default)]
struct Html {
    blocks: Vec<Block>,
    line: Line,
    style: Style,
    heading: u8,
    quote: usize,
    pre: bool,
    code: String,
    /// 番号つきなら次の番号
    lists: Vec<Option<u32>>,
    marker: Option<String>,
    table: Vec<Vec<Line>>,
    in_cell: bool,
}

impl Html {
    fn text(&mut self, raw: &str) {
        let decoded = entities(raw);
        if self.pre {
            self.code.push_str(&decoded);
            return;
        }
        let mut s = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
        let open = self.line.text.is_empty() || self.line.text.ends_with(' ');
        if decoded.starts_with(char::is_whitespace) && !open && !s.is_empty() {
            s.insert(0, ' ');
        }
        if decoded.ends_with(char::is_whitespace) && !(s.is_empty() && open) {
            s.push(' ');
        }
        self.line.push(&s, self.style);
    }

    fn flush(&mut self) {
        if self.in_cell {
            return;
        }
        let mut line = std::mem::take(&mut self.line);
        let end = line.text.trim_end().len();
        line.text.truncate(end);
        line.spans.retain_mut(|(r, _)| {
            r.end = r.end.min(end);
            r.start < r.end
        });
        if line.text.is_empty() {
            return;
        }
        let block = if self.heading > 0 {
            Block::Heading(self.heading, line)
        } else if let Some(marker) = self.marker.take() {
            Block::Item { depth: self.lists.len().saturating_sub(1).min(5), marker, line }
        } else if self.quote > 0 {
            Block::Quote(line)
        } else {
            Block::Paragraph(line)
        };
        self.blocks.push(block);
    }

    fn tag(&mut self, name: &str, closing: bool) {
        match name {
            "b" | "strong" => self.style.bold = !closing,
            "i" | "em" => self.style.italic = !closing,
            "s" | "del" | "strike" => self.style.strike = !closing,
            "a" => self.style.link = !closing,
            "code" | "kbd" if !self.pre => self.style.code = !closing,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = if closing { 0 } else { name.as_bytes()[1] - b'0' };
            }
            "ul" | "ol" => {
                self.flush();
                if closing {
                    self.lists.pop();
                } else {
                    self.lists.push((name == "ol").then_some(1));
                }
            }
            "li" => {
                self.flush();
                if !closing {
                    self.marker = Some(match self.lists.last_mut() {
                        Some(Some(n)) => {
                            *n += 1;
                            format!("{}.", *n - 1)
                        }
                        _ => "•".into(),
                    });
                }
            }
            "blockquote" => {
                self.flush();
                self.quote = if closing { self.quote.saturating_sub(1) } else { self.quote + 1 };
            }
            "pre" => {
                self.flush();
                self.pre = !closing;
                if closing {
                    let text = std::mem::take(&mut self.code).trim_matches('\n').to_string();
                    self.blocks.push(Block::Code { lang: String::new(), text });
                }
            }
            "hr" => {
                self.flush();
                self.blocks.push(Block::Rule);
            }
            "br" => {
                if self.pre {
                    self.code.push('\n');
                } else if self.in_cell {
                    self.line.push(" ", self.style);
                } else {
                    self.flush();
                }
            }
            "table" => {
                self.in_cell = false;
                self.flush();
                if closing && !self.table.is_empty() {
                    self.blocks.push(Block::Table(std::mem::take(&mut self.table)));
                }
            }
            "tr" if !closing => self.table.push(Vec::new()),
            "td" | "th" => {
                if closing {
                    self.in_cell = false;
                    let mut cell = std::mem::take(&mut self.line);
                    let end = cell.text.trim_end().len();
                    cell.text.truncate(end);
                    cell.spans.retain_mut(|(r, _)| {
                        r.end = r.end.min(end);
                        r.start < r.end
                    });
                    if let Some(row) = self.table.last_mut() {
                        row.push(cell);
                    }
                } else {
                    self.flush();
                    self.in_cell = true;
                    self.line = Line::default();
                }
            }
            "p" | "div" | "section" | "article" | "header" | "footer" | "nav" | "main" | "aside" | "dt" | "dd" | "figure" | "figcaption" | "caption" | "title" | "form" | "button" => self.flush(),
            _ => {}
        }
    }
}

pub fn html(text: &str) -> Vec<Block> {
    let mut h = Html::default();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        h.text(&rest[..at]);
        rest = &rest[at..];
        if let Some(body) = rest.strip_prefix("<!--") {
            rest = body.find("-->").map_or("", |e| &body[e + 3..]);
            continue;
        }
        if !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')) {
            h.text("<");
            rest = &rest[1..];
            continue;
        }
        // 引用符の中の > では閉じない
        let mut quote = None;
        let end = rest.char_indices().find_map(|(i, c)| match (quote, c) {
            (None, '>') => Some(i),
            (None, '"' | '\'') => {
                quote = Some(c);
                None
            }
            (Some(q), c) if c == q => {
                quote = None;
                None
            }
            _ => None,
        });
        let Some(end) = end else {
            rest = "";
            break;
        };
        let inner = &rest[1..end];
        let closing = inner.starts_with('/');
        let name: String = inner.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        rest = &rest[end + 1..];
        if !closing && matches!(name.as_str(), "script" | "style" | "svg" | "template") {
            let close = format!("</{name}");
            // ASCII だけの小文字化なので、位置は変わらない
            rest = rest.to_ascii_lowercase().find(&close).map_or("", |e| &rest[e..]);
            continue;
        }
        h.tag(&name, closing);
    }
    h.text(rest);
    h.in_cell = false;
    h.flush();
    if !h.table.is_empty() {
        h.blocks.push(Block::Table(std::mem::take(&mut h.table)));
    }
    h.blocks
}

// ---- 色分け ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Token {
    Comment,
    Text,
    Number,
    Keyword,
    /// 関数名・タグ名
    Name,
    /// 設定や JSON の項目名・属性名
    Key,
}

struct Syntax {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    keywords: &'static str,
    ignore_case: bool,
    /// 「名前:」「名前=」を項目名にする
    keys: bool,
}

const fn syntax(line: &'static [&'static str], block: Option<(&'static str, &'static str)>, quotes: &'static [char], keywords: &'static str) -> Syntax {
    Syntax { line, block, quotes, keywords, ignore_case: false, keys: false }
}

const C_BLOCK: Option<(&str, &str)> = Some(("/*", "*/"));
const Q: &[char] = &['"', '\''];
const QB: &[char] = &['"', '\'', '`'];

fn syntax_of(lang: &str) -> Option<Syntax> {
    Some(match lang.to_ascii_lowercase().as_str() {
        "rs" | "rust" => syntax(&["//"], C_BLOCK, &['"'], "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while"),
        "py" | "python" => syntax(&["#"], None, Q, "and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return True try while with yield self"),
        "js" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" | "vue" | "svelte" => syntax(&["//"], C_BLOCK, QB, "async await break case catch class const continue default delete do else enum export extends false finally for from function if implements import in instanceof interface let new null of return static super switch this throw true try type typeof undefined var void while yield"),
        "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "go" | "kt" | "swift" | "php" => syntax(&["//"], C_BLOCK, QB, "abstract auto bool boolean break byte case catch char class const continue default defer delete do double else enum extends extern false final finally float for func fun go goto if implements import in int interface long namespace new nil null override package private protected public return short signed sizeof static string struct super switch template this throw throws true try typedef union unsigned using val var virtual void volatile while"),
        "ps1" | "psm1" | "powershell" => Syntax { ignore_case: true, ..syntax(&["#"], Some(("<#", "#>")), Q, "begin break catch continue do else elseif end exit filter finally for foreach function if in param process return switch throw trap try until while") },
        "sh" | "bash" => syntax(&["#"], None, Q, "case do done elif else esac export fi for function if in local return then until while"),
        "bat" | "cmd" => Syntax { ignore_case: true, ..syntax(&["::", "rem "], None, &['"'], "call do echo else endlocal errorlevel exist exit for goto if in not pause set setlocal shift start") },
        "sql" => Syntax { ignore_case: true, ..syntax(&["--"], C_BLOCK, Q, "add all alter and as asc begin between by case commit create default delete desc distinct drop else end exists foreign from group having in index inner insert into is join key left like limit not null on or order outer primary references right rollback select set table union unique update values view when where with") },
        "rb" => syntax(&["#"], None, Q, "begin break case class def do else elsif end ensure false for if in module next nil not or redo rescue retry return self super then true unless until when while yield"),
        "lua" => syntax(&["--"], None, Q, "and break do else elseif end false for function goto if in local nil not or repeat return then true until while"),
        "r" => syntax(&["#"], None, Q, "break else FALSE for function if in next NULL repeat return TRUE while"),
        "css" | "scss" => Syntax { keys: true, ..syntax(&[], C_BLOCK, Q, "important") },
        "json" | "jsonl" => Syntax { keys: true, ..syntax(&[], None, &['"'], "true false null") },
        "toml" | "ini" => Syntax { keys: true, ..syntax(&["#", ";"], None, Q, "true false") },
        "yaml" | "yml" => Syntax { keys: true, ..syntax(&["#"], None, Q, "true false null yes no") },
        _ => return None,
    })
}

fn markup(code: &str) -> Vec<(Range<usize>, Token)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(at) = code[i..].find('<') {
        i += at;
        if code[i..].starts_with("<!--") {
            let end = code[i..].find("-->").map_or(code.len(), |e| i + e + 3);
            out.push((i..end, Token::Comment));
            i = end;
            continue;
        }
        let end = code[i..].find('>').map_or(code.len(), |e| i + e);
        let tag = &code[i + 1..end];
        let name_len = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
        out.push((i + 1..i + 1 + name_len, Token::Name));
        let mut quote: Option<(usize, char)> = None;
        let mut word: Option<usize> = None;
        for (at, c) in tag[name_len..].char_indices() {
            let p = i + 1 + name_len + at;
            match quote {
                Some((from, q)) if c == q => {
                    out.push((from..p + 1, Token::Text));
                    quote = None;
                }
                Some(_) => {}
                None if c == '"' || c == '\'' => quote = Some((p, c)),
                None if c.is_alphanumeric() || c == '-' || c == ':' => word = word.or(Some(p)),
                None => {
                    if let Some(from) = word.take().filter(|_| c == '=') {
                        out.push((from..p, Token::Key));
                    }
                }
            }
        }
        i = (end + 1).min(code.len());
    }
    out.retain(|(r, _)| r.start < r.end);
    out
}

/// 色を付ける範囲（前から順で重ならない）。知らない言語は空
pub fn highlight(lang: &str, code: &str) -> Vec<(Range<usize>, Token)> {
    if matches!(lang.to_ascii_lowercase().as_str(), "html" | "htm" | "xml") {
        return markup(code);
    }
    let Some(s) = syntax_of(lang) else { return Vec::new() };
    let mut out = Vec::new();
    let mut i = 0;
    let word_char = |c: char| c.is_alphanumeric() || c == '_';
    while let Some(c) = code[i..].chars().next() {
        let rest = &code[i..];
        if let Some((open, close)) = s.block.filter(|(open, _)| rest.starts_with(open)) {
            let end = rest[open.len()..].find(close).map_or(code.len(), |e| i + open.len() + e + close.len());
            out.push((i..end, Token::Comment));
            i = end;
        } else if s.line.iter().any(|m| rest.as_bytes().get(..m.len()).is_some_and(|b| b.eq_ignore_ascii_case(m.as_bytes())))
            // 「#」は語の途中ではコメントにしない
            && !(c == '#' && code[..i].chars().next_back().is_some_and(|p| !p.is_whitespace()))
        {
            let end = rest.find('\n').map_or(code.len(), |e| i + e);
            out.push((i..end, Token::Comment));
            i = end;
        } else if s.quotes.contains(&c) {
            let mut end = code.len();
            let mut escaped = false;
            for (at, q) in rest.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                } else if q == '\\' {
                    escaped = true;
                } else if q == c {
                    end = i + at + 1;
                    break;
                } else if q == '\n' && c != '`' {
                    end = i + at;
                    break;
                }
            }
            let key = s.keys && code[end..].trim_start_matches([' ', '\t']).starts_with([':', '=']);
            out.push((i..end, if key { Token::Key } else { Token::Text }));
            i = end;
        } else if word_char(c) {
            let len = rest.find(|c: char| !(word_char(c) || (s.keys && c == '-'))).unwrap_or(rest.len());
            let word = &rest[..len];
            let after = rest[len..].trim_start_matches([' ', '\t']);
            let keyword = s.keywords.split(' ').any(|k| if s.ignore_case { k.eq_ignore_ascii_case(word) } else { k == word });
            let token = if c.is_ascii_digit() {
                Some(Token::Number)
            } else if keyword {
                Some(Token::Keyword)
            } else if s.keys && after.starts_with([':', '=']) {
                Some(Token::Key)
            } else if after.starts_with('(') {
                Some(Token::Name)
            } else {
                None
            };
            if let Some(token) = token {
                out.push((i..i + len, token));
            }
            i += len;
        } else {
            i += c.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|b| match b {
                Block::Heading(n, l) => format!("h{n}:{}", l.text),
                Block::Paragraph(l) => format!("p:{}", l.text),
                Block::Item { depth, marker, line } => format!("li{depth}{marker}{}", line.text),
                Block::Quote(l) => format!("q:{}", l.text),
                Block::Code { text, .. } => format!("code:{text}"),
                Block::Table(rows) => format!("table:{}", rows.iter().map(|r| r.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("/")).collect::<Vec<_>>().join(";")),
                Block::Rule => "hr".into(),
            })
            .collect()
    }

    #[test]
    fn reads_markdown() {
        let md = "# 見出し\n\n本文の**太字**と`code`と[リンク](http://x)\n続き\n\n- 一\n  - 二\n1. 三\n\n> 引用\n\n|a|b|\n|---|---|\n|1|2|\n\n```rs\nfn x() {}\n```\n---";
        assert_eq!(kinds(&markdown(md)), ["h1:見出し", "p:本文の太字とcodeとリンク続き", "li0•一", "li1•二", "li01.三", "q:引用", "table:a/b;1/2", "code:fn x() {}", "hr"]);
    }

    #[test]
    fn reads_html_without_running_it() {
        let page = "<html><head><title>題</title><style>p{}</style><script>alert('<p>x</p>')</script></head><body><h2>A &amp; B</h2><p>1 &lt; 2 <b>太字</b><br>次</p><ol><li>一</li><li>二</li></ol><table><tr><th>x</th></tr><tr><td> y </td></tr></table><pre>a\n  b</pre><!-- c -->end";
        assert_eq!(kinds(&html(page)), ["p:題", "h2:A & B", "p:1 < 2 太字", "p:次", "li01.一", "li02.二", "table:x;y", "code:a\n  b", "p:end"]);
    }

    #[test]
    fn colors_code() {
        let pick = |lang: &str, code: &'static str| highlight(lang, code).into_iter().map(|(r, t)| (&code[r], t)).collect::<Vec<_>>();
        assert_eq!(pick("rs", "let a = f(\"//x\"); // 注"), [("let", Token::Keyword), ("f", Token::Name), ("\"//x\"", Token::Text), ("// 注", Token::Comment)]);
        assert_eq!(pick("json", "{\"名\": 12}"), [("\"名\"", Token::Key), ("12", Token::Number)]);
        assert_eq!(pick("html", "<a href=\"x\">字</a>"), [("a", Token::Name), ("href", Token::Key), ("\"x\"", Token::Text), ("/a", Token::Name)]);
        assert!(pick("txt", "if 1").is_empty());
    }

    #[test]
    fn survives_broken_input() {
        for s in ["<", "<a href='", "<!--", "&#999999999;", "**", "`", "[a](", "```", "|\n|-|", "あ<い", "\"閉じない", "/*"] {
            markdown(s);
            html(s);
            for lang in ["rs", "html", "json", "bat"] {
                for (r, _) in highlight(lang, s) {
                    let _ = &s[r];
                }
            }
        }
    }
}
