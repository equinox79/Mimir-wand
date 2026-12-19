//! エクスプローラーとの接続: 右クリックメニューの登録と、複数選択を1つのウィンドウにまとめる処理

use std::fs::{self, File};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

/// 現在のユーザーだけの登録（管理者権限は不要）
const KEY: &str = r"HKCU\Software\Classes\*\shell\MimirWand";
const LABEL: &str = "Mimir-wand でリネーム";

fn reg(args: &[&str]) -> Result<bool> {
    let mut command = Command::new("reg.exe");
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(command.output().context("reg.exe を実行できません")?.status.success())
}

/// インストーラーで入れた場合、「インストールされているアプリ」の版番号を今の版に合わせる
pub fn sync_installed_version() {
    const UNINSTALL: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Mimir-wand";
    let installed = std::env::current_exe().ok().is_some_and(|exe| exe.with_file_name("uninstall.exe").is_file());
    if installed && reg(&["query", UNINSTALL]).unwrap_or(false) {
        let _ = reg(&["add", UNINSTALL, "/v", "DisplayVersion", "/d", env!("CARGO_PKG_VERSION"), "/f"]);
    }
}

/// この exe を右クリックメニューに登録する
pub fn register() -> Result<()> {
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy();
    let command_key = format!(r"{KEY}\command");
    let icon = format!("\"{exe}\",0");
    let command = format!("\"{exe}\" \"%1\"");
    let ok = reg(&["add", KEY, "/ve", "/d", LABEL, "/f"])?
        && reg(&["add", KEY, "/v", "Icon", "/d", &icon, "/f"])?
        // 16 個以上を選んでもメニューが出るようにする
        && reg(&["add", KEY, "/v", "MultiSelectModel", "/d", "Player", "/f"])?
        && reg(&["add", &command_key, "/ve", "/d", &command, "/f"])?;
    if !ok {
        bail!("右クリックメニューに登録できませんでした");
    }
    Ok(())
}

pub fn unregister() -> Result<()> {
    if exists() && !reg(&["delete", KEY, "/f"])? {
        bail!("右クリックメニューの登録を解除できませんでした");
    }
    Ok(())
}

/// この exe が登録されているか（exe を移動した後は false になり、登録し直せる）
pub fn is_registered() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut command = Command::new("reg.exe");
    command.args(["query", &format!(r"{KEY}\command"), "/ve"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    // reg.exe の出力はコードページに依存するので、ASCII で書かれた exe の名前の部分まで比べる
    let Ok(out) = command.output() else { return false };
    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    let full = exe.to_string_lossy().to_lowercase();
    let name = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    out.status.success() && if full.is_ascii() { text.contains(&full) } else { text.contains(&name) }
}

fn exists() -> bool {
    reg(&["query", KEY]).unwrap_or(false)
}

fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("mimir-wand")
}

/// ほかの起動がファイルを置いていく場所
pub struct Inbox {
    dir: PathBuf,
    /// 開いている間は、ほかの起動は自分が後から来たと分かる
    _lock: File,
}

/// エクスプローラーは選んだファイルの数だけ起動する。
/// 先に起動したものがあれば paths を渡して None を返す（呼び出し側は終了する）
pub fn single_instance(paths: &[PathBuf], after_update: bool) -> Result<Option<Inbox>> {
    let base = data_dir();
    let dir = base.join("inbox");
    fs::create_dir_all(&dir)?;
    let lock = File::options().create(true).truncate(false).write(true).open(base.join("instance.lock"))?;
    let mut locked = lock.try_lock();
    // 更新して起動し直したときは、前の版が終わるまで待つ
    for _ in 0..100 {
        if !after_update || !matches!(locked, Err(fs::TryLockError::WouldBlock)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        locked = lock.try_lock();
    }
    match locked {
        Ok(()) => {
            let inbox = Inbox { dir, _lock: lock };
            inbox.drop_stale();
            Ok(Some(inbox))
        }
        Err(fs::TryLockError::WouldBlock) => {
            send(&dir, paths)?;
            Ok(None)
        }
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

fn send(dir: &std::path::Path, paths: &[PathBuf]) -> Result<()> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let tmp = dir.join(format!("{nanos}-{}.tmp", std::process::id()));
    let lines: Vec<String> = paths
        .iter()
        .filter_map(|p| std::path::absolute(p).ok())
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    fs::write(&tmp, lines.join("\n"))?;
    // 書き終えてから、読まれる名前にする
    fs::rename(&tmp, tmp.with_extension("txt"))?;
    Ok(())
}

impl Inbox {
    /// 届いたファイルを取り出す。1件も届いていなければ None
    pub fn take(&self) -> Option<Vec<PathBuf>> {
        let mut entries: Vec<PathBuf> = fs::read_dir(&self.dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "txt"))
            .collect();
        if entries.is_empty() {
            return None;
        }
        entries.sort();
        let mut paths = Vec::new();
        for entry in entries {
            if let Ok(text) = fs::read_to_string(&entry) {
                if fs::remove_file(&entry).is_ok() {
                    paths.extend(text.lines().map(PathBuf::from));
                }
            }
        }
        Some(paths)
    }

    /// 前回の終了間際に届いて残ったものは読まない
    fn drop_stale(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else { return };
        for entry in entries.flatten() {
            let age = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a > Duration::from_secs(30)) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_receives_paths() {
        let dir = std::env::temp_dir().join(format!("mimir-wand-inbox-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let lock = File::create(dir.join("lock")).unwrap();
        let inbox = Inbox { dir: dir.clone(), _lock: lock };
        assert!(inbox.take().is_none());
        send(&dir, &[PathBuf::from(r"C:\a\議事録.pdf")]).unwrap();
        assert_eq!(inbox.take().unwrap(), [PathBuf::from(r"C:\a\議事録.pdf")]);
        assert!(inbox.take().is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
