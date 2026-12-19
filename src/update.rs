//! アプリ内の更新。GitHub Releases の latest.json を見て新しい版の zip を取得し、
//! minisign の署名を確かめてから exe を入れ替える。通信するのは、利用者が確認を頼んだときだけ
//! （起動時の確認は、設定でオンにした場合のみ）。

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;

/// 署名を確かめる公開鍵（tauri signer generate が作る .pub の中身）。空なら、アプリ内の更新は使わない
const PUBKEY: &str = include_str!("../assets/update.pub");
const ENDPOINT: &str = "https://github.com/equinox79/Mimir-wand/releases/latest/download/latest.json";
const DOWNLOADS: &str = "https://github.com/equinox79/Mimir-wand/releases/download/";
pub const PAGE: &str = "https://github.com/equinox79/Mimir-wand/releases/latest";
/// 配布物はこれより小さい。壊れた応答をいくらでも読み込まないための上限
const LIMIT: u64 = 300 * 1024 * 1024;
/// exe と一緒に配っている説明書き。exe の隣にあるものだけ新しくする
const DOCS: [&str; 6] = ["README.md", "CHANGELOG.md", "LICENSE", "THIRD_PARTY_LICENSES.txt", "docs/images/hero.webp", "docs/images/demo.webp"];

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    url: String,
    signature: String,
}

/// 署名の鍵を組み込んでビルドされているか
pub fn enabled() -> bool {
    !PUBKEY.trim().is_empty()
}

fn number(version: &str) -> Vec<u64> {
    version.trim().trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

fn parse(body: &str, current: &str) -> Result<Option<Update>> {
    let v: serde_json::Value = serde_json::from_str(body).context("latest.json が読めません")?;
    let version = v["version"].as_str().unwrap_or_default().trim_start_matches('v').to_string();
    if number(&version) <= number(current) {
        return Ok(None);
    }
    let windows = &v["platforms"]["windows-x86_64"];
    let (Some(url), Some(signature)) = (windows["url"].as_str(), windows["signature"].as_str()) else {
        bail!("latest.json に Windows 版がありません");
    };
    if !url.starts_with(DOWNLOADS) {
        bail!("配布元ではない場所を指しています");
    }
    Ok(Some(Update { version, url: url.into(), signature: signature.into() }))
}

/// 新しい版があれば返す
pub fn check() -> Result<Option<Update>> {
    let body = match ureq::get(ENDPOINT).timeout(std::time::Duration::from_secs(20)).call() {
        Ok(response) => response.into_string()?,
        Err(ureq::Error::Status(404, _)) => bail!("配布ページに、更新の情報がまだありません"),
        Err(ureq::Error::Status(code, _)) => bail!("更新の情報を取得できません（GitHub の応答 {code}）"),
        Err(ureq::Error::Transport(_)) => bail!("GitHub に接続できません。ネットワークを確かめてください"),
    };
    parse(&body, env!("CARGO_PKG_VERSION"))
}

/// tauri signer の鍵と署名は、minisign の文字列を base64 で包んだもの
fn unwrap(text: &str) -> Result<String> {
    Ok(String::from_utf8(base64::engine::general_purpose::STANDARD.decode(text.trim())?)?)
}

fn verify(data: &[u8], signature: &str, key: &str) -> Result<()> {
    let key = minisign_verify::PublicKey::decode(&unwrap(key)?).map_err(|e| anyhow!("{e}"))?;
    let signature = minisign_verify::Signature::decode(&unwrap(signature)?).map_err(|e| anyhow!("{e}"))?;
    key.verify(data, &signature, false).map_err(|e| anyhow!("署名を確認できません（{e}）"))
}

/// 署名を確かめた zip で、exe のあるフォルダを新しくする。
/// フォルダ名に版が入っているので、署名済みの古い版にすり替えられても受け付けない
fn apply(zip: &[u8], version: &str, exe: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(zip))?;
    let folder = format!("mimir-wand-{version}-windows-x64");
    // PowerShell の Compress-Archive は区切りに \ を使うことがある
    let names: Vec<String> = zip.file_names().map(String::from).collect();
    let mut read = |name: &str| -> Result<Option<Vec<u8>>> {
        let wanted = format!("{folder}/{name}");
        let Some(found) = names.iter().find(|n| n.replace('\\', "/") == wanted) else { return Ok(None) };
        let mut data = Vec::new();
        zip.by_name(found)?.take(LIMIT).read_to_end(&mut data)?;
        Ok(Some(data))
    };
    let program = read("mimir-wand.exe")?.with_context(|| format!("配布物の中身が {version} ではありません"))?;
    let dir = exe.parent().context("exe の場所が分かりません")?;
    let new = exe.with_extension("new.exe");
    let old = exe.with_extension("old.exe");
    fs::write(&new, program).with_context(|| format!("{} に書き込めません", dir.display()))?;
    let _ = fs::remove_file(&old);
    // 実行中の exe は上書きできないが、名前は変えられる
    fs::rename(exe, &old).context("今の exe の名前を変えられません")?;
    if let Err(e) = fs::rename(&new, exe) {
        let _ = fs::rename(&old, exe);
        return Err(e).context("新しい exe を置けません");
    }
    for name in DOCS {
        let path = dir.join(name);
        if path.is_file() {
            if let Some(data) = read(name)? {
                let _ = fs::write(path, data);
            }
        }
    }
    Ok(())
}

/// 取得して、確かめて、入れ替える。戻り値は起動し直す exe
pub fn install(update: &Update) -> Result<PathBuf> {
    let response = ureq::get(&update.url).call().context("新しい版を取得できません")?;
    let mut data = Vec::new();
    response.into_reader().take(LIMIT).read_to_end(&mut data)?;
    verify(&data, &update.signature, PUBKEY)?;
    let exe = std::env::current_exe()?;
    apply(&data, &update.version, &exe)?;
    Ok(exe)
}

/// 前の版の exe が残っていれば消す
pub fn clean_up() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(exe.with_extension("old.exe"));
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn latest(version: &str, url: &str) -> String {
        format!(r#"{{"version":"{version}","platforms":{{"windows-x86_64":{{"url":"{url}","signature":"s"}}}}}}"#)
    }

    #[test]
    fn only_newer_versions_from_our_releases() {
        let ok = format!("{DOWNLOADS}v0.2.0/a.zip");
        assert_eq!(parse(&latest("0.2.0", &ok), "0.1.10").unwrap().unwrap().version, "0.2.0");
        assert!(parse(&latest("0.1.9", &ok), "0.1.10").unwrap().is_none());
        assert!(parse(&latest("0.1.10", &ok), "0.1.10").unwrap().is_none());
        assert!(parse(&latest("9.0.0", "https://example.com/a.zip"), "0.1.0").is_err());
    }

    fn package(version: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in [("mimir-wand.exe", "new program"), ("README.md", "new readme"), ("LICENSE", "new license")] {
            zip.start_file(format!("mimir-wand-{version}-windows-x64\\{name}"), zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn swaps_the_exe_and_keeps_other_files() {
        let dir = std::env::temp_dir().join(format!("mimir-wand-update-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("mimir-wand.exe");
        fs::write(&exe, "old program").unwrap();
        fs::write(dir.join("README.md"), "old readme").unwrap();
        // 版が合わない配布物は、何も変えずに断る
        assert!(apply(&package("0.1.0"), "0.2.0", &exe).is_err());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "old program");
        apply(&package("0.2.0"), "0.2.0", &exe).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "new program");
        assert_eq!(fs::read_to_string(dir.join("README.md")).unwrap(), "new readme");
        assert!(!dir.join("LICENSE").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// 公開する前の確認: dist の配布物を、組み込んだ公開鍵で確かめて入れ替えまで通す。
    /// scripts/release.ps1 の後に cargo test -- --ignored built_release
    #[test]
    #[ignore]
    fn built_release() {
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("dist");
        let latest = fs::read_to_string(dist.join("latest.json")).unwrap();
        let update = parse(&latest, "0.0.0").unwrap().unwrap();
        assert_eq!(update.version, env!("CARGO_PKG_VERSION"));
        let zip = fs::read(dist.join(update.url.rsplit('/').next().unwrap())).unwrap();
        verify(&zip, &update.signature, PUBKEY).unwrap();
        let dir = std::env::temp_dir().join(format!("mimir-wand-release-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("mimir-wand.exe");
        fs::write(&exe, "old").unwrap();
        apply(&zip, &update.version, &exe).unwrap();
        assert!(fs::metadata(&exe).unwrap().len() > 1_000_000);
        let _ = fs::remove_dir_all(&dir);
    }
    /// tauri signer で作った署名を受け付け、中身が変われば断る（testdata の鍵は試験専用）
    #[test]
    fn checks_the_signature() {
        let key = include_str!("../testdata/update/test.key.pub");
        let data = include_bytes!("../testdata/update/signed.txt");
        let signature = include_str!("../testdata/update/signed.txt.sig");
        verify(data, signature, key).unwrap();
        let mut changed = data.to_vec();
        changed[0] ^= 1;
        assert!(verify(&changed, signature, key).is_err());
    }
}
