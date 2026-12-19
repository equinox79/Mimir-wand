//! Word・Excel・PowerPoint（docx / xlsx / pptx）の中身を、見出し・段落・表の並びにする。
//! 画面で確かめることと、モデルに本文を渡すことに使う。画像・図形・グラフ・体裁は読まない。

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};

use crate::rich::{Block, Line};

/// 1つの部品を読む上限（圧縮で小さく見せた巨大ファイルに備える）
const MAX_PART: u64 = 8 * 1024 * 1024;
const MAX_BLOCKS: usize = 600;
const MAX_SHEETS: usize = 10;
const MAX_SLIDES: usize = 60;
const MAX_ROWS: usize = 200;
const MAX_COLUMNS: usize = 12;

type Zip = zip::ZipArchive<File>;

pub fn is_office(ext: &str) -> bool {
    matches!(ext, "docx" | "xlsx" | "pptx")
}

pub fn blocks(path: &Path) -> Result<Vec<Block>> {
    let mut zip = zip::ZipArchive::new(File::open(path)?).context("開けません")?;
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut out = match ext.as_str() {
        "docx" => document(&mut zip)?,
        "xlsx" => workbook(&mut zip)?,
        _ => slides(&mut zip)?,
    };
    if out.len() > MAX_BLOCKS {
        out.truncate(MAX_BLOCKS);
        out.push(note("…（続きは「開く」で確認してください）"));
    }
    Ok(out)
}

/// 同じ内容を文字だけにする。表は1行ずつ、セルは空白で区切る
pub fn plain(blocks: &[Block]) -> String {
    let mut out = String::new();
    for block in blocks {
        match block {
            Block::Heading(_, line) | Block::Paragraph(line) | Block::Quote(line) | Block::Item { line, .. } => {
                out.push_str(&line.text);
                out.push('\n');
            }
            Block::Table(rows) => {
                for row in rows {
                    out.push_str(&row.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("  "));
                    out.push('\n');
                }
            }
            Block::Code { text, .. } => out.push_str(text),
            Block::Rule => {}
        }
    }
    out
}

fn line(text: impl Into<String>) -> Line {
    Line { text: text.into(), spans: Vec::new() }
}

fn note(text: &str) -> Block {
    Block::Quote(line(text))
}

fn part(zip: &mut Zip, name: &str) -> Option<String> {
    let mut xml = String::new();
    zip.by_name(name).ok()?.take(MAX_PART).read_to_string(&mut xml).ok()?;
    Some(xml)
}

// ---- XML を順に読む ----

enum Event<'a> {
    /// タグ名と属性。`<a/>` は Open と Close の両方を出す
    Open(&'a str, &'a str),
    Close(&'a str),
    Text(&'a str),
}

fn walk<'a>(xml: &'a str, mut each: impl FnMut(Event<'a>)) {
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        if at > 0 {
            each(Event::Text(&rest[..at]));
        }
        rest = &rest[at + 1..];
        let Some(end) = rest.find('>') else { return };
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            each(Event::Close(name.trim()));
        } else if !tag.starts_with(['?', '!']) {
            let body = tag.strip_suffix('/').unwrap_or(tag);
            let (name, attrs) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
            each(Event::Open(name, attrs));
            if tag.ends_with('/') {
                each(Event::Close(name));
            }
        }
    }
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim();
        let value = rest[eq + 1..].trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let end = value[1..].find(quote)?;
        if key == name {
            return Some(unescape(&value[1..1 + end]));
        }
        rest = &value[end + 2..];
    }
    None
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest.find(';').filter(|&end| end <= 10).and_then(|end| {
            let c = match &rest[1..end] {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                n => n
                    .strip_prefix("#x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((c, end))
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

/// 関係の一覧（rId → 部品の名前）。base は関係を持つ部品のフォルダ
fn relations(zip: &mut Zip, name: &str, base: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    walk(&part(zip, name).unwrap_or_default(), |e| {
        if let Event::Open("Relationship", a) = e
            && let (Some(id), Some(target)) = (attr(a, "Id"), attr(a, "Target"))
        {
            let full = match target.strip_prefix('/') {
                Some(absolute) => absolute.to_string(),
                None => format!("{base}/{target}"),
            };
            map.insert(id, full);
        }
    });
    map
}

// ---- Word ----

/// 段落の様式の番号 → 見出しの段。日本語版の Word は番号が "1" などになるので、様式の名前で見分ける
fn heading_styles(xml: &str) -> HashMap<String, u8> {
    let (mut map, mut id) = (HashMap::new(), String::new());
    walk(xml, |e| match e {
        Event::Open("w:style", a) => id = attr(a, "w:styleId").unwrap_or_default(),
        Event::Open("w:name", a) => {
            let name = attr(a, "w:val").unwrap_or_default().to_lowercase();
            let level = if name == "title" { Some(1) } else { name.strip_prefix("heading ").and_then(|n| n.parse().ok()) };
            if let Some(level) = level {
                map.insert(id.clone(), level);
            }
        }
        _ => {}
    });
    map
}

fn document(zip: &mut Zip) -> Result<Vec<Block>> {
    let headings = heading_styles(&part(zip, "word/styles.xml").unwrap_or_default());
    let xml = part(zip, "word/document.xml").context("本文がありません")?;
    let mut out = Vec::new();
    // 表の中の表は、外側のセルに文字をまとめる
    let (mut depth, mut rows, mut row, mut cell) = (0u32, Vec::new(), Vec::new(), String::new());
    let (mut text, mut heading, mut item, mut in_text) = (String::new(), None, None, false);
    walk(&xml, |e| match e {
        Event::Open("w:tbl", _) => depth += 1,
        Event::Close("w:tbl") => {
            depth = depth.saturating_sub(1);
            if depth == 0 && !rows.is_empty() {
                out.push(Block::Table(std::mem::take(&mut rows)));
            }
        }
        Event::Close("w:tr") if depth == 1 => {
            if rows.len() < MAX_ROWS {
                rows.push(std::mem::take(&mut row));
            }
            row.clear();
        }
        Event::Close("w:tc") if depth == 1 => {
            let value = std::mem::take(&mut cell);
            if row.len() < MAX_COLUMNS {
                row.push(line(value.trim()));
            }
        }
        Event::Open("w:pStyle", a) => heading = attr(a, "w:val").and_then(|v| headings.get(&v).copied()),
        Event::Open("w:ilvl", a) => item = attr(a, "w:val").and_then(|v| v.parse::<usize>().ok()),
        Event::Open("w:numId", _) => item = item.or(Some(0)),
        Event::Open("w:t", _) => in_text = true,
        Event::Close("w:t") => in_text = false,
        // 段落の設定にあるタブ位置の指定（w:tabs の中）は文字ではない
        Event::Open("w:tab", a) if attr(a, "w:pos").is_none() => text.push_str("    "),
        Event::Open("w:br", _) => text.push('\n'),
        Event::Text(t) if in_text => text.push_str(&unescape(t)),
        Event::Close("w:p") => {
            let value = std::mem::take(&mut text);
            let value = value.trim_end();
            if depth > 0 {
                if !value.is_empty() {
                    if !cell.is_empty() {
                        cell.push(' ');
                    }
                    cell.push_str(value);
                }
            } else if !value.is_empty() {
                out.push(match (heading, item) {
                    (Some(level), _) => Block::Heading(level, line(value)),
                    (None, Some(level)) => Block::Item { depth: level.min(5), marker: "・".into(), line: line(value) },
                    (None, None) => Block::Paragraph(line(value)),
                });
            }
            (heading, item) = (None, None);
        }
        _ => {}
    });
    Ok(out)
}

// ---- Excel ----

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Plain,
    Date,
    Time,
    Percent,
}

fn format_of(id: u32, custom: &HashMap<u32, String>) -> Format {
    match id {
        9 | 10 => Format::Percent,
        14..=17 | 22 | 27..=36 | 50..=58 => Format::Date,
        18..=21 | 45..=47 => Format::Time,
        _ => {
            let Some(code) = custom.get(&id) else { return Format::Plain };
            // 引用符と [ ] の中は、書式の記号ではない
            let mut bare = String::new();
            let (mut quoted, mut bracket) = (false, false);
            for c in code.chars() {
                match c {
                    '"' => quoted = !quoted,
                    '[' if !quoted => bracket = true,
                    ']' if !quoted => bracket = false,
                    _ if !quoted && !bracket => bare.push(c.to_ascii_lowercase()),
                    _ => {}
                }
            }
            if bare.contains(['y', 'd']) {
                Format::Date
            } else if bare.contains(['h', 's']) {
                Format::Time
            } else if bare.contains('%') {
                Format::Percent
            } else {
                Format::Plain
            }
        }
    }
}

/// 書式の番号（セルの s）→ 見せ方
fn cell_formats(xml: &str) -> Vec<Format> {
    let (mut custom, mut list, mut in_cells) = (HashMap::new(), Vec::new(), false);
    walk(xml, |e| match e {
        Event::Open("numFmt", a) => {
            if let (Some(id), Some(code)) = (attr(a, "numFmtId").and_then(|v| v.parse::<u32>().ok()), attr(a, "formatCode")) {
                custom.insert(id, code);
            }
        }
        Event::Open("cellXfs", _) => in_cells = true,
        Event::Close("cellXfs") => in_cells = false,
        Event::Open("xf", a) if in_cells => list.push(format_of(attr(a, "numFmtId").and_then(|v| v.parse().ok()).unwrap_or(0), &custom)),
        _ => {}
    });
    list
}

/// Excel の日付の通し番号（1900年方式は 1899-12-30 からの日数）を年月日にする
fn date_of(serial: i64, from_1904: bool) -> String {
    // 1970-01-01 は 1900年方式で 25569
    let days = serial - 25569 + if from_1904 { 1462 } else { 0 };
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{day:02}")
}

fn number(raw: &str, format: Format, from_1904: bool) -> String {
    let Ok(v) = raw.parse::<f64>() else { return raw.to_string() };
    // 計算の誤差（0.1+0.2 など）の端数を落とす
    let tidy = |v: f64| {
        let s = format!("{v:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    match format {
        Format::Date if (1.0..2_958_466.0).contains(&v) => date_of(v.floor() as i64, from_1904),
        Format::Time => {
            let minutes = (v.fract() * 1440.).round() as i64;
            format!("{}:{:02}", minutes / 60, minutes % 60)
        }
        Format::Percent => format!("{}%", tidy(v * 100.)),
        _ => tidy(v),
    }
}

/// "C12" の列（0始まり）
fn column(reference: &str) -> Option<usize> {
    let n = reference.chars().take_while(char::is_ascii_uppercase).fold(0usize, |n, c| n.saturating_mul(26).saturating_add(c as usize - 'A' as usize + 1));
    n.checked_sub(1)
}

fn shared_strings(xml: &str) -> Vec<String> {
    let (mut list, mut text, mut in_text, mut phonetic) = (Vec::new(), String::new(), false, false);
    walk(xml, |e| match e {
        // ふりがな（rPh）は本文ではない
        Event::Open("rPh", _) => phonetic = true,
        Event::Close("rPh") => phonetic = false,
        Event::Open("t", _) => in_text = !phonetic,
        Event::Close("t") => in_text = false,
        Event::Text(t) if in_text => text.push_str(&unescape(t)),
        Event::Close("si") => list.push(std::mem::take(&mut text)),
        _ => {}
    });
    list
}

fn sheet(xml: &str, strings: &[String], formats: &[Format], from_1904: bool) -> (Vec<Vec<Line>>, bool) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let (mut at, mut kind, mut format, mut value, mut in_value, mut cut) = (0, String::new(), Format::Plain, String::new(), false, false);
    walk(xml, |e| match e {
        Event::Open("c", a) => {
            at = attr(&a, "r").and_then(|r| column(&r)).unwrap_or(row.len());
            kind = attr(&a, "t").unwrap_or_default();
            format = attr(&a, "s").and_then(|s| s.parse::<usize>().ok()).and_then(|s| formats.get(s).copied()).unwrap_or(Format::Plain);
            value.clear();
        }
        Event::Open("v" | "t", _) => in_value = true,
        Event::Close("v" | "t") => in_value = false,
        Event::Text(t) if in_value => value.push_str(&unescape(t)),
        Event::Close("c") if !value.is_empty() => {
            if at >= MAX_COLUMNS {
                cut = true;
                return;
            }
            let shown = match kind.as_str() {
                "s" => value.parse::<usize>().ok().and_then(|i| strings.get(i).cloned()).unwrap_or_default(),
                "b" => if value == "1" { "TRUE" } else { "FALSE" }.to_string(),
                "str" | "inlineStr" | "e" => value.clone(),
                _ => number(&value, format, from_1904),
            };
            if row.len() <= at {
                row.resize(at + 1, String::new());
            }
            row[at] = shown.replace('\n', " ");
        }
        Event::Close("row") => {
            let done = std::mem::take(&mut row);
            // 書式だけの空の行は出さない
            if done.iter().all(String::is_empty) {
                return;
            }
            if rows.len() < MAX_ROWS {
                rows.push(done);
            } else {
                cut = true;
            }
        }
        _ => {}
    });
    (rows.into_iter().map(|r| r.into_iter().map(line).collect()).collect(), cut)
}

fn workbook(zip: &mut Zip) -> Result<Vec<Block>> {
    let book = part(zip, "xl/workbook.xml").context("ブックがありません")?;
    let links = relations(zip, "xl/_rels/workbook.xml.rels", "xl");
    let (mut sheets, mut from_1904) = (Vec::new(), false);
    walk(&book, |e| match e {
        Event::Open("sheet", a) => {
            if let (Some(name), Some(id)) = (attr(a, "name"), attr(a, "r:id")) {
                sheets.push((name, id));
            }
        }
        Event::Open("workbookPr", a) => from_1904 = matches!(attr(a, "date1904").as_deref(), Some("1" | "true")),
        _ => {}
    });
    let strings = shared_strings(&part(zip, "xl/sharedStrings.xml").unwrap_or_default());
    let formats = cell_formats(&part(zip, "xl/styles.xml").unwrap_or_default());
    // 画面が重くならないように、全部のシートを合わせた行数にも上限を置く
    let (mut out, mut left) = (Vec::new(), MAX_ROWS * 2);
    for (name, id) in sheets.iter().take(MAX_SHEETS) {
        let Some(xml) = links.get(id).and_then(|p| part(zip, p)) else { continue };
        let (mut rows, mut cut) = sheet(&xml, &strings, &formats, from_1904);
        if left == 0 {
            out.push(note("…（残りのシートは「開く」で確認してください）"));
            break;
        }
        cut |= rows.len() > left;
        rows.truncate(left);
        left -= rows.len();
        out.push(Block::Heading(3, line(name.as_str())));
        if rows.is_empty() {
            out.push(note("（空のシート）"));
            continue;
        }
        out.push(Block::Table(rows));
        if cut {
            out.push(note("…（行や列の続きは「開く」で確認してください）"));
        }
    }
    if sheets.len() > MAX_SHEETS {
        out.push(note("…（ほかのシートは「開く」で確認してください）"));
    }
    Ok(out)
}

// ---- PowerPoint ----

fn slide(xml: &str, out: &mut Vec<Block>) {
    let (mut rows, mut row, mut cell) = (Vec::new(), Vec::new(), String::new());
    let (mut text, mut in_text, mut in_table, mut title) = (String::new(), false, false, false);
    walk(xml, |e| match e {
        Event::Open("p:sp", _) => title = false,
        Event::Open("p:ph", a) => title = matches!(attr(a, "type").as_deref(), Some("title" | "ctrTitle")),
        Event::Open("a:tbl", _) => in_table = true,
        Event::Close("a:tbl") => {
            in_table = false;
            if !rows.is_empty() {
                out.push(Block::Table(std::mem::take(&mut rows)));
            }
        }
        Event::Close("a:tr") => {
            if rows.len() < MAX_ROWS {
                rows.push(std::mem::take(&mut row));
            }
            row.clear();
        }
        Event::Close("a:tc") => {
            let value = std::mem::take(&mut cell);
            if row.len() < MAX_COLUMNS {
                row.push(line(value.trim()));
            }
        }
        Event::Open("a:t", _) => in_text = true,
        Event::Close("a:t") => in_text = false,
        Event::Open("a:br", _) => text.push('\n'),
        Event::Text(t) if in_text => text.push_str(&unescape(t)),
        Event::Close("a:p") => {
            let value = std::mem::take(&mut text);
            let value = value.trim_end();
            if value.is_empty() {
                return;
            }
            if in_table {
                if !cell.is_empty() {
                    cell.push(' ');
                }
                cell.push_str(value);
            } else if title {
                out.push(Block::Heading(2, line(value)));
            } else {
                out.push(Block::Paragraph(line(value)));
            }
        }
        _ => {}
    });
}

fn slides(zip: &mut Zip) -> Result<Vec<Block>> {
    let show = part(zip, "ppt/presentation.xml").context("スライドがありません")?;
    let links = relations(zip, "ppt/_rels/presentation.xml.rels", "ppt");
    // 並び順はファイル名ではなく、この一覧のとおり
    let mut ids = Vec::new();
    walk(&show, |e| {
        if let Event::Open("p:sldId", a) = e
            && let Some(id) = attr(a, "r:id")
        {
            ids.push(id);
        }
    });
    let mut out = Vec::new();
    for (n, id) in ids.iter().take(MAX_SLIDES).enumerate() {
        let Some(xml) = links.get(id).and_then(|p| part(zip, p)) else { continue };
        if n > 0 {
            out.push(Block::Rule);
        }
        out.push(note(&format!("スライド {}", n + 1)));
        slide(&xml, &mut out);
    }
    if ids.len() > MAX_SLIDES {
        out.push(note("…（続きは「開く」で確認してください）"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make(name: &str, parts: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("mimir-wand-office-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for (part, xml) in parts {
            zip.start_file(*part, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    #[test]
    fn reads_word_headings_and_tables() {
        let path = make(
            "a.docx",
            &[
                ("word/styles.xml", r#"<w:styles><w:style w:styleId="1"><w:name w:val="heading 1"/></w:style></w:styles>"#),
                (
                    "word/document.xml",
                    r#"<w:document><w:body><w:p><w:pPr><w:pStyle w:val="1"/></w:pPr><w:r><w:t>領収書</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">A &amp; </w:t></w:r><w:r><w:t>B</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>品目</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl></w:body></w:document>"#,
                ),
            ],
        );
        let found = blocks(&path).unwrap();
        assert!(matches!(&found[0], Block::Heading(1, l) if l.text == "領収書"));
        assert_eq!(plain(&found), "領収書\nA & B\n品目  \n");
    }

    #[test]
    fn reads_excel_numbers_and_dates() {
        let path = make(
            "a.xlsx",
            &[
                ("xl/workbook.xml", r#"<workbook><sheets><sheet name="明細" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
                ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#),
                ("xl/sharedStrings.xml", r#"<sst><si><t>日付</t><rPh sb="0" eb="2"><t>ヒヅケ</t></rPh></si></sst>"#),
                ("xl/styles.xml", r#"<styleSheet><numFmts><numFmt numFmtId="176" formatCode="yyyy&quot;年&quot;m&quot;月&quot;d&quot;日&quot;"/></numFmts><cellXfs><xf numFmtId="0"/><xf numFmtId="176"/></cellXfs></styleSheet>"#),
                ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row><row r="2"><c r="A2" s="1"><v>46331</v></c><c r="C2"><v>0.30000000000000004</v></c></row><row r="3"><c r="A3" s="1"/></row></sheetData></worksheet>"#),
            ],
        );
        assert_eq!(plain(&blocks(&path).unwrap()), "明細\n日付\n2026-11-05    0.3\n");
    }

    #[test]
    fn reads_slides_in_their_order() {
        let body = |t: &str| format!(r#"<p:sld><p:sp><p:nvPr><p:ph type="title"/></p:nvPr><a:p><a:r><a:t>{t}</a:t></a:r></a:p></p:sp></p:sld>"#);
        let (first, second) = (body("はじめ"), body("つぎ"));
        let path = make(
            "a.pptx",
            &[
                ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId1"/></p:sldIdLst></p:presentation>"#),
                ("ppt/_rels/presentation.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="slides/slide1.xml"/><Relationship Id="rId2" Target="slides/slide2.xml"/></Relationships>"#),
                ("ppt/slides/slide1.xml", &second),
                ("ppt/slides/slide2.xml", &first),
            ],
        );
        assert_eq!(plain(&blocks(&path).unwrap()), "スライド 1\nはじめ\nスライド 2\nつぎ\n");
    }
}
