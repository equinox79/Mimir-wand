//! 圧縮ファイル。**展開はしない**。中のファイル名の一覧（単独の .gz は中身の先頭）を読む。
//! zip は zip クレート、tar / tar.gz / tar.bz2 / lzh は Windows 標準の tar.exe を使う。

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

/// モデルに見せる名前の数と、1つの名前の長さ
const MAX_NAMES: usize = 150;
const MAX_NAME: usize = 120;
/// tar の一覧はここまで読んだら打ち切る（大きすぎる圧縮ファイルのため）
const MAX_LISTED: usize = 5_000;

const DOUBLE: [&str; 4] = [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"];

/// (名前, 拡張子)。拡張子は「.」付きで、`.tar.gz` のような2段は1つとして扱う
pub fn split_name(path: &Path) -> (String, String) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    if let Some(d) = DOUBLE.iter().find(|d| lower.ends_with(*d) && name.len() > d.len()) {
        let at = name.len() - d.len();
        return (name[..at].to_string(), name[at..].to_string());
    }
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (stem, ext)
}

pub fn is_archive(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "zip" | "tar" | "gz" | "tgz" | "bz" | "bz2" | "tbz" | "tbz2" | "lzh" | "lha" | "lhz")
}

struct Listing {
    names: Vec<String>,
    /// 数えた件数。more なら、これより多い
    count: usize,
    more: bool,
}

impl Listing {
    fn push(&mut self, name: &str) {
        let name = name.trim_start_matches("./").trim();
        // フォルダだけの行と、OS が勝手に入れるものは数えない
        if name.is_empty() || name.ends_with('/') || name.starts_with("__MACOSX/") || name.ends_with(".DS_Store") || name.ends_with("Thumbs.db") {
            return;
        }
        self.count += 1;
        if self.names.len() < MAX_NAMES {
            self.names.push(name.chars().take(MAX_NAME).collect());
        }
    }
}

fn zip_listing(path: &Path, list: &mut Listing) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(path)?).context("zip を開けません")?;
    for i in 0..zip.len() {
        if list.count >= MAX_LISTED {
            list.more = true;
            break;
        }
        // 中身は読まない。名前は UTF-8 か Shift_JIS
        let entry = zip.by_index_raw(i)?;
        list.push(&crate::naming::decode(entry.name_raw()).replace('\\', "/"));
    }
    Ok(())
}

fn tar_program() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(root).join("System32").join("tar.exe")
}

fn tar_listing(path: &Path, list: &mut Listing) -> Result<()> {
    let mut command = Command::new(tar_program());
    command.arg("-tf").arg(path).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().context("tar.exe を起動できません")?;
    let mut out = BufReader::new(child.stdout.take().context("一覧を読めません")?);
    let mut line = Vec::new();
    while out.read_until(b'\n', &mut line)? > 0 {
        list.push(crate::naming::decode(&line).trim_end());
        line.clear();
        if list.count >= MAX_LISTED {
            list.more = true;
            let _ = child.kill();
            break;
        }
    }
    let status = child.wait()?;
    if !list.more && !status.success() && list.count == 0 {
        bail!("圧縮ファイルの一覧を読めません（壊れているか、パスワード付きかもしれません）");
    }
    Ok(())
}

/// 単独の .gz：元の名前と、中身が文章ならその先頭
fn gzip_text(path: &Path) -> Result<String> {
    let mut decoder = flate2::read::GzDecoder::new(BufReader::new(File::open(path)?));
    let mut head = Vec::new();
    (&mut decoder).take(8 * 1024).read_to_end(&mut head).context("gz を読めません")?;
    let name = decoder.header().and_then(|h| h.filename()).map(crate::naming::decode).unwrap_or_default();
    let body = if head.contains(&0) { String::new() } else { crate::naming::decode(&head) };
    if name.is_empty() && body.trim().is_empty() {
        bail!("gz の中身から名前を決められる情報がありません");
    }
    Ok(format!("これは gzip で圧縮された1つのファイルです。\n元の名前: {name}\n中身の先頭:\n{body}"))
}

/// モデルに読ませる文章
pub fn describe(path: &Path) -> Result<String> {
    let (_, ext) = split_name(path);
    let ext = ext.to_ascii_lowercase();
    let mut list = Listing { names: Vec::new(), count: 0, more: false };
    match ext.as_str() {
        ".zip" => zip_listing(path, &mut list)?,
        ".gz" => return gzip_text(path),
        ".bz" | ".bz2" => bail!("単独の .bz2 は中を読めません（.tar.bz2 は読めます）"),
        _ => tar_listing(path, &mut list)?,
    }
    if list.count == 0 {
        bail!("圧縮ファイルの中にファイルがありません");
    }
    let total = if list.more { format!("{} 件以上", list.count) } else { format!("{} 件", list.count) };
    Ok(format!("これは圧縮ファイルです。中のファイル名の一覧（全 {total}）:\n{}", list.names.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_double_extensions() {
        let split = |p: &str| split_name(Path::new(p));
        assert_eq!(split("写真.TAR.GZ"), ("写真".into(), ".TAR.GZ".into()));
        assert_eq!(split("a.b.zip"), ("a.b".into(), ".zip".into()));
        assert_eq!(split(".tar.gz"), (".tar".into(), ".gz".into()));
        assert!(is_archive(Path::new("x.lzh")) && is_archive(Path::new("x.lhz")) && !is_archive(Path::new("x.docx")));
    }

    #[cfg(windows)]
    #[test]
    fn lists_archives_without_extracting() {
        let dir = std::env::temp_dir().join(format!("mimir-wand-arc-{}", std::process::id()));
        let src = dir.join("src");
        std::fs::create_dir_all(&src).unwrap();
        // tar.exe は名前を OS の文字コードで扱うので、英語の Windows（GitHub Actions）では ASCII の名前で試す
        let ascii = std::env::var_os("CI").is_some();
        let (inner, base) = if ascii { ("estimate_2026-11.txt", "bundle") } else { ("見積書_2026年11月.txt", "束") };
        std::fs::write(src.join(inner), "x").unwrap();
        for (ext, flag) in [("tar", "-cf"), ("tar.gz", "-czf"), ("tar.bz2", "-cjf")] {
            let file = format!("{base}.{ext}");
            let ok = Command::new(tar_program()).arg(flag).arg(dir.join(&file)).arg("-C").arg(&src).arg(".").status().unwrap().success();
            assert!(ok);
            let text = describe(&dir.join(&file)).unwrap();
            assert!(text.contains("全 1 件") && text.contains(inner), "{file}: {text}");
        }
        // zip（中身なしの項目でよい）
        let mut zip = zip::ZipWriter::new(File::create(dir.join("a.zip")).unwrap());
        zip.start_file("資料/図面.txt", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
        zip.finish().unwrap();
        assert!(describe(&dir.join("a.zip")).unwrap().contains("資料/図面.txt"));
        // 単独の gz
        let mut gz = flate2::GzBuilder::new().filename("report.txt").write(File::create(dir.join("s.gz")).unwrap(), Default::default());
        std::io::Write::write_all(&mut gz, "月次報告".as_bytes()).unwrap();
        gz.finish().unwrap();
        let text = describe(&dir.join("s.gz")).unwrap();
        assert!(text.contains("report.txt") && text.contains("月次報告"));
        std::fs::write(dir.join("bad.lzh"), "not an archive").unwrap();
        assert!(describe(&dir.join("bad.lzh")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
