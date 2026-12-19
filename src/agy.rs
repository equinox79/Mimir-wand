//! インストール済みの agy（Antigravity CLI）に読ませる。**中身がクラウドに送られる**。
//!
//! agy はファイルの読み書き・コマンド実行・Web 検索ができるエージェントで、画面なしで呼んでも
//! 作業フォルダの外を読め、拒否ルールだけでは Web 検索を止められない。読ませた書類に指示が
//! 紛れていても何もできないように、専用のフォルダに PreToolUse フックを置き、このアプリ自身が
//! 「渡した画像1枚の読み取り」以外のすべてのツールを拒否する。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

const TIMEOUT: Duration = Duration::from_secs(180);
const IMAGE: &str = "input.jpg";
const LOG: &str = "gate.log";
/// フックに加えて、拒否ルールも掛ける
const DENY: &str = r#"{"allowNonWorkspaceAccess":false,"permissions":{"deny":["command(*)","write_file(*)","read_url(*)","execute_url(*)","mcp(*)"]}}"#;

fn program() -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(env("LOCALAPPDATA").map(|a| a.join("agy").join("bin")))
        .map(|dir| dir.join("agy.exe"))
        .find(|p| p.is_file())
}

pub fn available() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| program().is_some())
}

fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

/// `agy models` の一覧（モデル名だけ）
pub fn models() -> Result<Vec<String>> {
    let agy = program().context("agy がインストールされていません")?;
    let out = hidden(Command::new(agy).arg("models")).stdin(Stdio::null()).output()?;
    let list = parse_models(&String::from_utf8_lossy(&out.stdout));
    if list.is_empty() {
        bail!("agy のモデル一覧を取れません（agy login でサインインしてください）");
    }
    Ok(list)
}

fn parse_models(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.split_once('\t')).map(|(id, _)| id.trim().to_string()).collect()
}

fn same_file(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => norm(&a) == norm(&b),
        _ => norm(a) == norm(b),
    }
}

/// フックに渡された内容から返事を決める。許すのは dir の画像の読み取りだけ
fn decide(input: &str, dir: &Path) -> &'static str {
    const DENIED: &str = r#"{"decision":"deny","reason":"blocked by Mimir-wand"}"#;
    let Ok(v) = serde_json::from_str::<serde_json::Value>(input) else { return DENIED };
    // モデルを呼ぶ前のフック。動いていることの記録だけが目的
    if v["hookEventName"] == "PreInvocation" {
        return "{}";
    }
    let call = &v["toolCall"];
    let reads = matches!(call["name"].as_str(), Some("read_file" | "view_file"));
    let image = dir.join(IMAGE);
    let only_image = call["args"].as_object().is_some_and(|args| {
        let paths: Vec<&str> = args.values().filter_map(|v| v.as_str()).filter(|s| s.contains(['/', '\\'])).collect();
        !paths.is_empty() && paths.iter().all(|p| same_file(Path::new(p), &image))
    });
    if reads && only_image && image.is_file() { r#"{"decision":"allow"}"# } else { DENIED }
}

/// フックとして呼ばれたとき（`mimir-wand.exe --agy-gate`）。作業フォルダは `.agents`
pub fn gate() {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let agents = std::env::current_dir().unwrap_or_default();
    let dir = agents.parent().map(Path::to_path_buf).unwrap_or_default();
    let answer = decide(&input, &dir);
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(agents.join(LOG)) {
        let _ = writeln!(log, "{answer}");
    }
    println!("{answer}");
}

/// フックを置き、agy に渡す前に、実際に動いて拒否を返すことを確かめる
fn install_gate(dir: &Path) -> Result<PathBuf> {
    let agents = dir.join(".agents");
    std::fs::create_dir_all(&agents)?;
    let exe = match std::env::var_os("MIMIR_WAND_GATE_EXE") {
        Some(exe) if cfg!(test) => PathBuf::from(exe),
        _ => std::env::current_exe()?,
    };
    let script = agents.join("gate.cmd");
    std::fs::write(&script, format!("@echo off\r\nchcp 65001>nul\r\n\"{}\" --agy-gate\r\n", exe.display()))?;
    let command = format!("\"{}\"", script.display());
    let hook = serde_json::json!({ "command": command, "timeout": 20 });
    let hooks = serde_json::json!({ "mimir-wand-gate": {
        "PreToolUse": [{ "matcher": "*", "hooks": [hook] }],
        "PreInvocation": [hook],
    }});
    std::fs::write(agents.join("hooks.json"), serde_json::to_string_pretty(&hooks)?)?;

    let mut check = Command::new(&script);
    let mut child = hidden(&mut check).current_dir(&agents).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    child.stdin.take().context("入力を渡せません")?.write_all(br#"{"hookEventName":"PreToolUse","toolCall":{"name":"run_command","args":{}}}"#)?;
    let out = child.wait_with_output()?;
    if !String::from_utf8_lossy(&out.stdout).contains(r#""deny""#) {
        bail!("安全装置が動かないので、agy には送りませんでした");
    }
    let _ = std::fs::remove_file(agents.join(LOG));
    Ok(agents)
}

/// system の指示で user（と画像）を読ませ、返事の文章を返す
pub fn ask(model: &str, system: &str, user: &str, image: Option<&[u8]>) -> Result<String> {
    let agy = program().context("agy がインストールされていません")?;
    // 読み取りは1件ずつなので、フォルダは起動ごとに1つ
    let dir = std::env::temp_dir().join("mimir-wand-agy").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let result = run(&agy, &dir, model, system, user, image);
    // 渡した画像を残さない
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn run(agy: &Path, dir: &Path, model: &str, system: &str, user: &str, image: Option<&[u8]>) -> Result<String> {
    let agents = install_gate(dir)?;
    let mut text = format!("{system}\n\n---\n{user}");
    match image {
        Some(image) => {
            // 作り直せない画像は送らない（撮影地が付いたまま出ていかないように）
            let jpeg = crate::claude::shrink(image, 1568).context("画像を変換できないので送りませんでした")?;
            let file = dir.join(IMAGE);
            std::fs::write(&file, jpeg)?;
            text.push_str(&format!("\n画像ファイル {} を読み取りツールで開いて判定してください。ほかのツールは使わないでください。", file.display()));
        }
        None => text.push_str("\nツールは使わず、上の内容だけで判定してください。"),
    }
    let message = serde_json::json!({ "event": "user", "message": { "role": "user", "content": [{ "type": "text", "text": text }] } });
    std::fs::write(dir.join("deny.json"), DENY)?;

    let mut command = Command::new(agy);
    command
        .args(["-p", "", "--input-format", "stream-json", "--output-format", "stream-json", "--sandbox"])
        .arg("--add-dir")
        .arg(dir)
        .arg("--settings")
        .arg(dir.join("deny.json"));
    if !model.is_empty() {
        command.args(["--model", model]);
    }
    command.current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = hidden(&mut command).spawn().context("agy を起動できません")?;

    let drain = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = pipe.read_to_string(&mut text);
            text
        })
    };
    let stdout = drain(Box::new(child.stdout.take().context("出力を読めません")?));
    let stderr = drain(Box::new(child.stderr.take().context("出力を読めません")?));
    let mut stdin = child.stdin.take().context("入力を渡せません")?;
    let written = writeln!(stdin, "{message}");
    drop(stdin);

    let start = Instant::now();
    while child.try_wait()?.is_none() {
        if start.elapsed() > TIMEOUT {
            let _ = child.kill();
            bail!("agy が時間内に終わりませんでした");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let out = stdout.join().unwrap_or_default();
    let err = stderr.join().unwrap_or_default();
    // フックが一度も呼ばれていなければ、安全装置が効いていなかったことになる
    if !agents.join(LOG).is_file() {
        written.context("agy に入力を渡せません")?;
        bail!("agy の安全装置が働きませんでした（{}）", err.trim().chars().take(200).collect::<String>());
    }
    result_of(&out).unwrap_or_else(|| bail!("agy が失敗しました: {}", err.trim().chars().take(200).collect::<String>()))
}

fn result_of(output: &str) -> Option<Result<String>> {
    let last = output
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|v| v["event"] == "result")?;
    let result = &last["result"];
    let text = result["response"].as_str().unwrap_or_default().to_string();
    Some(if result["status"] != "SUCCESS" || text.is_empty() {
        Err(anyhow::anyhow!("agy が失敗しました: {}", result["error"].as_str().unwrap_or("返事がありません")))
    } else {
        Ok(text)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_allows_only_the_given_image() {
        let dir = std::env::temp_dir().join(format!("mimir-wand-gate-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(IMAGE), b"x").unwrap();
        let ask = |name: &str, args: serde_json::Value| {
            let input = serde_json::json!({ "hookEventName": "PreToolUse", "toolCall": { "name": name, "args": args } });
            decide(&input.to_string(), &dir).contains("allow")
        };
        let image = dir.join(IMAGE).display().to_string();
        assert!(ask("read_file", serde_json::json!({ "Path": image })));
        assert!(!ask("read_file", serde_json::json!({ "Path": dir.join("..").join("secret.txt").display().to_string() })));
        assert!(!ask("read_file", serde_json::json!({ "Path": image, "Other": r"C:\secret.txt" })));
        assert!(!ask("read_file", serde_json::json!({})));
        assert!(!ask("search_web", serde_json::json!({ "query": image })));
        assert!(!ask("run_command", serde_json::json!({ "CommandLine": "dir" })));
        assert!(decide("broken", &dir).contains("deny"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_models_and_results() {
        assert_eq!(parse_models("Fetching available models...\ngemini-x-low\tGemini X (Low)\n"), ["gemini-x-low"]);
        let out = "{\"event\":\"init\"}\n{\"event\":\"result\",\"result\":{\"status\":\"SUCCESS\",\"response\":\"{}\"}}\n";
        assert_eq!(result_of(out).unwrap().unwrap(), "{}");
    }
}
