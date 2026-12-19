//! アプリに内蔵のモデル。Ollama などを入れなくても、この PC の中だけで読める。
//!
//! 推論は llama.cpp の llama-server（MIT）を子プロセスで動かす。実行ファイルとモデルは大きいので
//! exe には入れず、利用者がウィザードで選んだときにダウンロードする。版と SHA-256 は固定。
//! 置き場は `MIMIR_WAND_MODELS`、なければ `%LOCALAPPDATA%\mimir-wand\models`。

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine;

pub struct File {
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

pub struct Model {
    pub id: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub weights: File,
    pub projector: File,
}

const RUNTIME_VERSION: &str = "b13501";
const RUNTIME: File = File {
    name: "llama-b13501-bin-win-vulkan-x64.zip",
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13501/llama-b13501-bin-win-vulkan-x64.zip",
    size: 31_040_684,
    sha256: "570843e0363b8735fa055ec81c9ccbff0eb1f65421a8d266a0bd6c30b5cd7219",
};

pub const MODELS: [Model; 2] = [
    Model {
        id: "qwen3.5-4b",
        label: "軽量（Qwen3.5 4B）",
        note: "メモリ 8GB 以上の PC 向け",
        weights: File {
            name: "Qwen3.5-4B-Q4_K_M.gguf",
            url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf",
            size: 2_740_937_888,
            sha256: "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
        },
        projector: File {
            name: "Qwen3.5-4B-mmproj-F16.gguf",
            url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/mmproj-F16.gguf",
            size: 672_423_616,
            sha256: "cd88edcf8d031894960bb0c9c5b9b7e1fea6ebee02b9f7ce925a00d12891f864",
        },
    },
    Model {
        id: "qwen3.5-9b",
        label: "高精度（Qwen3.5 9B）",
        note: "GPU のある PC か、メモリ 16GB 以上向け",
        weights: File {
            name: "Qwen3.5-9B-Q4_K_M.gguf",
            url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/3885219b6810b007914f3a7950a8d1b469d598a5/Qwen3.5-9B-Q4_K_M.gguf",
            size: 5_680_522_464,
            sha256: "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8",
        },
        projector: File {
            name: "Qwen3.5-9B-mmproj-F16.gguf",
            url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/3885219b6810b007914f3a7950a8d1b469d598a5/mmproj-F16.gguf",
            size: 918_166_080,
            sha256: "f70dc3509053962b0d0d3ee8a7eacebf5d60aa560cad78254ae8698516ae029f",
        },
    },
];

pub fn model(id: &str) -> &'static Model {
    MODELS.iter().find(|m| m.id == id).unwrap_or(&MODELS[0])
}

fn local_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("mimir-wand")
}

pub fn models_dir() -> PathBuf {
    std::env::var_os("MIMIR_WAND_MODELS").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| local_data().join("models"))
}

fn runtime_dir() -> PathBuf {
    local_data().join("runtime").join(RUNTIME_VERSION)
}

fn server_exe() -> PathBuf {
    runtime_dir().join("llama-server.exe")
}

/// ダウンロード済みで大きさが合うか（ハッシュはダウンロードの直後に確かめている）
fn present(path: &Path, file: &File) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() == file.size)
}

pub fn installed(model: &Model) -> bool {
    let dir = models_dir();
    server_exe().is_file() && present(&dir.join(model.weights.name), &model.weights) && present(&dir.join(model.projector.name), &model.projector)
}

/// これからダウンロードする量（バイト）
pub fn needed(model: &Model) -> u64 {
    let dir = models_dir();
    let mut total = if server_exe().is_file() { 0 } else { RUNTIME.size };
    for file in [&model.weights, &model.projector] {
        if !present(&dir.join(file.name), file) {
            total += file.size;
        }
    }
    total
}

/// ダウンロードの進み具合（画面と共有する）
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: u64,
    pub cancel: AtomicBool,
}

/// Windows の certutil で SHA-256 を計算する
fn sha256(path: &Path) -> Result<String> {
    let mut command = Command::new("certutil.exe");
    command.arg("-hashfile").arg(path).arg("SHA256");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = command.output().context("ハッシュを計算できません")?;
    // 見出しは言語で変わるので、64桁の16進の行を探す
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().replace(' ', "").to_lowercase())
        .find(|l| l.len() == 64 && l.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("ハッシュを計算できません")
}

/// 途中まで取れている分に続けて取り、SHA-256 が合ったものだけを正しい名前にする
fn fetch(file: &File, dest: &Path, progress: &Progress) -> Result<()> {
    let part = dest.with_extension("part");
    let mut have = fs::metadata(&part).map_or(0, |m| m.len());
    let mut request = ureq::get(file.url);
    if have > 0 && have < file.size {
        request = request.set("Range", &format!("bytes={have}-"));
    }
    if have < file.size {
        let response = request.call().context("ダウンロードできません（通信を確かめてください）")?;
        // 続きから送れないサーバーは、最初からやり直す
        if have > 0 && response.status() != 206 {
            have = 0;
        }
        let mut out = fs::OpenOptions::new().create(true).write(true).append(have > 0).truncate(have == 0).open(&part)?;
        progress.done.fetch_add(have, Ordering::Relaxed);
        let mut reader = response.into_reader();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            if progress.cancel.load(Ordering::Relaxed) {
                bail!("中止しました（次は続きから取ります）");
            }
            let n = reader.read(&mut buf).context("ダウンロードが途切れました（もう一度押すと続きから取ります）")?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            have += n as u64;
            progress.done.fetch_add(n as u64, Ordering::Relaxed);
        }
    }
    if have < file.size {
        bail!("ダウンロードが途切れました（もう一度押すと続きから取ります）");
    }
    if have != file.size || sha256(&part)? != file.sha256 {
        let _ = fs::remove_file(&part);
        bail!("{} の内容が想定と違うので捨てました", file.name);
    }
    fs::rename(&part, dest)?;
    Ok(())
}

pub fn download(model: &Model, progress: &Progress) -> Result<()> {
    if !server_exe().is_file() {
        let dir = runtime_dir();
        fs::create_dir_all(&dir)?;
        let zip_path = dir.join(RUNTIME.name);
        fetch(&RUNTIME, &zip_path, progress)?;
        zip::ZipArchive::new(fs::File::open(&zip_path)?)?.extract(&dir)?;
        let _ = fs::remove_file(&zip_path);
        if !server_exe().is_file() {
            bail!("llama-server が見つかりません");
        }
    }
    let dir = models_dir();
    fs::create_dir_all(&dir).with_context(|| format!("モデルの置き場を作れません: {}", dir.display()))?;
    for file in [&model.weights, &model.projector] {
        let dest = dir.join(file.name);
        if !present(&dest, file) {
            fetch(file, &dest, progress)?;
        }
    }
    Ok(())
}

struct Server {
    child: Child,
    id: &'static str,
    port: u16,
    key: String,
}

static SERVER: Mutex<Option<Server>> = Mutex::new(None);

/// このアプリが終わったら、OS が子プロセスも終わらせるようにする
#[cfg(windows)]
fn tie_to_app(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    unsafe {
        // ジョブの手がかりは閉じない（閉じるのはプロセスの終了時）
        let Ok(job) = CreateJobObjectW(None, None) else { return };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let _ = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        let _ = AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()));
    }
}

#[cfg(not(windows))]
fn tie_to_app(_: &Child) {}

/// 起動していなければ起動して、(ポート, 合言葉) を返す
fn server(model: &'static Model) -> Result<(u16, String)> {
    let mut slot = SERVER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = slot.as_mut() {
        if s.id == model.id && s.child.try_wait()?.is_none() {
            return Ok((s.port, s.key.clone()));
        }
        let _ = s.child.kill();
        *slot = None;
    }
    if !installed(model) {
        bail!("内蔵モデルがまだありません。設定の「読み取り」からダウンロードしてください");
    }
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    // ほかのプログラムやページから使われないようにする合言葉
    let key = {
        use std::hash::{BuildHasher, RandomState};
        format!("{:016x}{:016x}", RandomState::new().hash_one(port), RandomState::new().hash_one(std::process::id()))
    };
    let dir = models_dir();
    let log = fs::File::create(runtime_dir().join("server.log"))?;
    let mut command = Command::new(server_exe());
    command
        .arg("-m")
        .arg(dir.join(model.weights.name))
        .arg("--mmproj")
        .arg(dir.join(model.projector.name))
        .args(["--host", "127.0.0.1", "--port", &port.to_string(), "-c", "8192", "--jinja"])
        // 読み取りは1件ずつ。画像の下限は Qwen の画像モデルの推奨値
        .args(["-np", "1", "--image-min-tokens", "1024"])
        .env("LLAMA_API_KEY", &key)
        .current_dir(runtime_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().context("llama-server を起動できません")?;
    tie_to_app(&child);
    // モデルの読み込みが終わるまで待つ
    let start = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            bail!("llama-server が起動できませんでした（{}）", runtime_dir().join("server.log").display());
        }
        if ureq::get(&format!("http://127.0.0.1:{port}/health")).timeout(Duration::from_secs(2)).call().is_ok() {
            break;
        }
        if start.elapsed() > Duration::from_secs(180) {
            let _ = child.kill();
            bail!("モデルの読み込みが時間内に終わりませんでした");
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    *slot = Some(Server { child, id: model.id, port, key: key.clone() });
    Ok((port, key))
}

/// このモデルが、もう読み込まれているか（起動の途中は、まだ）
pub fn loaded(id: &str) -> bool {
    let Ok(mut slot) = SERVER.try_lock() else { return false };
    slot.as_mut().is_some_and(|s| s.id == model(id).id && matches!(s.child.try_wait(), Ok(None)))
}

/// 読み取る前に、モデルを読み込んでおく
pub fn load(id: &str) -> Result<()> {
    server(model(id)).map(|_| ())
}

/// system の指示で user（と画像）を読ませ、返事の文章を返す
pub fn ask(id: &str, system: &str, user: &str, image: Option<&[u8]>) -> Result<String> {
    let (port, key) = server(model(id))?;
    let mut content = vec![serde_json::json!({ "type": "text", "text": user })];
    if let Some(image) = image {
        let jpeg = crate::claude::shrink(image, 1568)?;
        let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
        content.push(serde_json::json!({ "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{data}") } }));
    }
    let body = serde_json::json!({
        "messages": [{ "role": "system", "content": system }, { "role": "user", "content": content }],
        "temperature": 0,
        "max_tokens": 600,
        "response_format": { "type": "json_object" },
        "chat_template_kwargs": { "enable_thinking": false },
    });
    let response: serde_json::Value = ureq::post(&format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .set("Authorization", &format!("Bearer {key}"))
        .timeout(Duration::from_secs(300))
        .send_json(body)
        .context("内蔵モデルが応答しません")?
        .into_json()?;
    Ok(response["choices"][0]["message"]["content"].as_str().context("返事がありません")?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 実際にダウンロードする（数 GB）。`cargo test real_download -- --ignored` で、MIMIR_WAND_TEST_MODEL の種類を取る
    #[test]
    #[ignore]
    fn real_download() {
        let model = model(&std::env::var("MIMIR_WAND_TEST_MODEL").unwrap_or_default());
        let progress = Progress { total: needed(model), ..Default::default() };
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| download(model, &progress));
            let mut shown = 0;
            while !worker.is_finished() {
                std::thread::sleep(Duration::from_secs(1));
                let tenth = progress.done.load(Ordering::Relaxed) * 10 / progress.total.max(1);
                if tenth > shown {
                    shown = tenth;
                    println!("{}0%", tenth);
                }
            }
            worker.join().unwrap().unwrap();
        });
        assert!(installed(model));
        println!("done: {}", models_dir().display());
    }
    #[test]
    fn catalog_is_pinned() {
        let files = MODELS.iter().flat_map(|m| [&m.weights, &m.projector]).chain([&RUNTIME]);
        for f in files {
            assert_eq!(f.sha256.len(), 64, "{}", f.name);
            assert!(f.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(f.url.starts_with("https://") && !f.url.contains("/resolve/main/"));
        }
        assert_eq!(model("unknown").id, MODELS[0].id);
    }

    /// 通信せずに確かめる：途中まで取れているファイルが完成していれば、名前を直すだけ
    #[test]
    fn finishes_a_complete_part_and_rejects_a_wrong_one() {
        let dir = std::env::temp_dir().join(format!("mimir-wand-fetch-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = File { name: "a.bin", url: "https://invalid.invalid/a", size: 3, sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" };
        let dest = dir.join(file.name);
        fs::write(dest.with_extension("part"), "abc").unwrap();
        fetch(&file, &dest, &Progress::default()).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"abc");
        fs::write(dest.with_extension("part"), "xyz").unwrap();
        assert!(fetch(&file, &dest, &Progress::default()).is_err());
        assert!(!dest.with_extension("part").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
