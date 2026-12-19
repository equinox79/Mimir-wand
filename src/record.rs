//! 判定ルールを育てるための記録: 出した案と、人がどう決めたか。
//! %LOCALAPPDATA%\mimir-wand\decisions.jsonl に1件1行で足していく。ファイルの中身は残さず、外にも送らない。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::naming::{Candidate, Fields};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// 1件ずつ確定した
    Renamed,
    /// 一括適用した（個別には見ていないかもしれない）
    RenamedAll,
    Skipped,
    /// 改名を元に戻した
    Undone,
}

#[derive(Serialize)]
pub struct Decision<'a> {
    pub time: u64,
    pub action: Action,
    /// 元の名前（拡張子つき）と、あったフォルダ
    pub original: String,
    pub folder: String,
    /// 取得元のドメイン（Windows が記録している場合）
    pub source: Option<String>,
    pub model: &'a str,
    /// モデルが読み取った項目。解析に失敗したものは None
    pub fields: Option<&'a Fields>,
    pub date_from_exif: bool,
    pub place: Option<&'a str>,
    pub candidates: &'a [Candidate],
    /// 選んでいた案（0 始まり）
    pub chosen: Option<usize>,
    /// 実際に付けた名前（拡張子なし）。スキップは None
    pub result: Option<String>,
    /// 選んでいた案を書き換えてから付けたか
    pub edited: bool,
}

pub struct Seen<'a> {
    pub path: &'a Path,
    pub model: &'a str,
    pub fields: &'a Fields,
    pub candidates: &'a [Candidate],
    pub chosen: usize,
}

impl<'a> Decision<'a> {
    /// path は改名する前の場所。result は実際に付けた名前
    pub fn new(action: Action, seen: Seen<'a>, result: Option<String>) -> Self {
        let chosen = seen.candidates.get(seen.chosen);
        let analyzed = !seen.candidates.is_empty();
        Decision {
            time: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            action,
            original: seen.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            folder: seen.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            source: source_domain(seen.path),
            model: seen.model,
            fields: analyzed.then_some(seen.fields),
            date_from_exif: seen.fields.date_from_exif,
            place: seen.fields.place.as_ref().map(|p| p.name.as_str()),
            candidates: seen.candidates,
            chosen: chosen.map(|_| seen.chosen),
            edited: matches!((&result, chosen), (Some(r), Some(c)) if *r != c.stem),
            result,
        }
    }
}

/// ダウンロード元のドメインだけを取り出す（URL にはログイン用の文字列が混じることがある）
pub fn source_domain(path: &Path) -> Option<String> {
    let mut stream = path.as_os_str().to_os_string();
    stream.push(":Zone.Identifier");
    domain_of(&fs::read_to_string(stream).ok()?)
}

fn domain_of(zone: &str) -> Option<String> {
    let url = zone.lines().find_map(|l| l.strip_prefix("HostUrl="))?.trim();
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

pub fn path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("mimir-wand").join("decisions.jsonl")
}

pub fn append(file: &Path, decision: &Decision) -> Result<()> {
    fs::create_dir_all(file.parent().context("保存先がありません")?)?;
    let mut line = serde_json::to_string(decision)?;
    line.push('\n');
    fs::OpenOptions::new().create(true).append(true).open(file)?.write_all(line.as_bytes())?;
    Ok(())
}

pub fn count(file: &Path) -> usize {
    fs::read_to_string(file).map_or(0, |t| t.lines().count())
}

pub fn clear(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_domain() {
        let zone = "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://user:pw@Example.co.jp:443/a/b?token=secret\r\n";
        assert_eq!(domain_of(zone).as_deref(), Some("example.co.jp"));
        assert_eq!(domain_of("HostUrl=about:internet"), None);
    }

    #[test]
    fn appends_and_clears() {
        let file = std::env::temp_dir().join(format!("mimir-wand-record-{}.jsonl", std::process::id()));
        let _ = clear(&file);
        let fields = Fields { title: "議事録".into(), ..Default::default() };
        let candidates = [Candidate { stem: "20261213_議事録".into(), note: "案".into(), score: 92 }];
        let seen = || Seen { path: Path::new(r"C:\a\scan.pdf"), model: "m", fields: &fields, candidates: &candidates, chosen: 0 };
        let edited = Decision::new(Action::Renamed, seen(), Some("理事会".into()));
        assert!(edited.edited);
        append(&file, &edited).unwrap();
        append(&file, &Decision::new(Action::Skipped, seen(), None)).unwrap();
        assert_eq!(count(&file), 2);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(r#""action":"renamed""#) && text.contains(r#""original":"scan.pdf""#));
        clear(&file).unwrap();
        assert_eq!(count(&file), 0);
    }
}
