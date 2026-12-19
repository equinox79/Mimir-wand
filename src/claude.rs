//! インストール済みの claude CLI に読ませる。**中身がクラウドに送られる**。
//! サインインは CLI のものを使い、アプリは API キーを持たない。ツールは全部切る。

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine;

pub const MODELS: [&str; 3] = ["haiku", "sonnet", "opus"];

/// 画像の長い辺の上限。これより大きいものは縮める
const MAX_EDGE: u32 = 1568;
const TIMEOUT: Duration = Duration::from_secs(180);

/// claude CLI の場所。公式インストーラー・npm のどちらで入れても見つける
fn program() -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(env("USERPROFILE").map(|h| h.join(".local").join("bin")))
        .chain(env("APPDATA").map(|a| a.join("npm")))
        .flat_map(|dir| [dir.join("claude.exe"), dir.join("claude.cmd")])
        .find(|p| p.is_file())
}

/// 入っていなければ、画面に claude の選択肢を出さない
pub fn available() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| program().is_some())
}

/// 画像を JPEG に作り直す。元の EXIF（GPS を含む）は引き継がない
#[cfg(windows)]
pub fn shrink(data: &[u8], max_edge: u32) -> Result<Vec<u8>> {
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    };
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};

    let input = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&input)?;
    writer.WriteBytes(data)?;
    writer.StoreAsync()?.get()?;
    writer.DetachStream()?;
    input.Seek(0)?;

    let decoder = BitmapDecoder::CreateAsync(&input)?.get()?;
    let (w, h) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    let scale = (max_edge as f64 / w.max(h) as f64).min(1.0);
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(((w as f64 * scale) as u32).max(1))?;
    transform.SetScaledHeight(((h as f64 * scale) as u32).max(1))?;
    let bitmap = decoder
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Ignore,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .get()?;

    let output = InMemoryRandomAccessStream::new()?;
    let encoder = BitmapEncoder::CreateAsync(BitmapEncoder::JpegEncoderId()?, &output)?.get()?;
    encoder.SetSoftwareBitmap(&bitmap)?;
    encoder.FlushAsync()?.get()?;

    let size = output.Size()? as u32;
    let reader = DataReader::CreateDataReader(&output.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.get()?;
    let mut jpeg = vec![0u8; size as usize];
    reader.ReadBytes(&mut jpeg)?;
    Ok(jpeg)
}

#[cfg(not(windows))]
pub fn shrink(_: &[u8], _: u32) -> Result<Vec<u8>> {
    bail!("画像の変換は Windows だけです")
}

/// system の指示で user（と画像）を読ませ、返事の文章を返す
pub fn ask(model: &str, system: &str, user: &str, image: Option<&[u8]>) -> Result<String> {
    let mut content = Vec::new();
    if let Some(image) = image {
        // 作り直せない画像は送らない（撮影地が付いたまま出ていかないように）
        let jpeg = shrink(image, MAX_EDGE).context("画像を変換できないので送りませんでした")?;
        let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
        content.push(serde_json::json!({ "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": data } }));
    }
    // 指示は本文と一緒に標準入力で渡す（.cmd 版は改行のある引数を受け取れない）
    content.push(serde_json::json!({ "type": "text", "text": format!("{system}\n\n---\n{user}") }));
    let message = serde_json::json!({ "type": "user", "message": { "role": "user", "content": content } });

    // 手元のプロジェクトの設定を拾わないように、空のフォルダで動かす
    let dir = std::env::temp_dir().join("mimir-wand-claude");
    std::fs::create_dir_all(&dir)?;
    let mut command = Command::new(program().context("claude CLI がインストールされていません")?);
    command
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        .args(["--tools", "", "--strict-mcp-config", "--safe-mode", "--no-session-persistence"])
        .args(["--model", model, "--system-prompt", "指示どおりの JSON オブジェクトだけを返す。"])
        .current_dir(dir)
        .env_remove("CLAUDECODE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().context("claude CLI を起動できません（インストールされていますか）")?;

    // 出力を読みながら待つ（パイプが詰まらないように）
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
            bail!("claude CLI が時間内に終わりませんでした");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let out = stdout.join().unwrap_or_default();
    let err = stderr.join().unwrap_or_default();
    match result_of(&out) {
        Some(result) => result,
        None => {
            written.context("claude CLI に入力を渡せません")?;
            bail!("claude CLI が失敗しました: {}", err.trim().chars().take(200).collect::<String>())
        }
    }
}

/// stream-json の出力から、最後の結果を取り出す
fn result_of(output: &str) -> Option<Result<String>> {
    let last = output
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|v| v["type"] == "result")?;
    let text = last["result"].as_str().unwrap_or_default().to_string();
    Some(if last["is_error"].as_bool().unwrap_or(false) || text.is_empty() {
        Err(anyhow::anyhow!("claude CLI が失敗しました: {}", text.chars().take(200).collect::<String>()))
    } else {
        Ok(text)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_result_line() {
        let out = "{\"type\":\"system\"}\n{\"type\":\"result\",\"is_error\":false,\"result\":\"{}\"}\n";
        assert_eq!(result_of(out).unwrap().unwrap(), "{}");
        assert!(result_of("{\"type\":\"result\",\"is_error\":true,\"result\":\"limit\"}").unwrap().is_err());
        assert!(result_of("not json").is_none());
    }

    /// JPEG の (幅, 高さ)
    #[cfg(windows)]
    fn size_of_jpeg(data: &[u8]) -> (u16, u16) {
        let mut at = 2;
        while at + 9 < data.len() {
            let len = u16::from_be_bytes([data[at + 2], data[at + 3]]) as usize;
            if matches!(data[at + 1], 0xC0..=0xC2) {
                let n = |i: usize| u16::from_be_bytes([data[at + i], data[at + i + 1]]);
                return (n(7), n(5));
            }
            at += 2 + len;
        }
        (0, 0)
    }

    /// EXIF の向き（90度回転）が反映されること
    #[cfg(windows)]
    #[test]
    fn shrink_applies_orientation() {
        // 32×16 の BMP を JPEG にして、向き=6 の EXIF を差し込む
        let (w, h) = (32u32, 16u32);
        let mut bmp = b"BM".to_vec();
        for v in [54 + w * h * 4, 0, 54, 40, w, h] {
            bmp.extend(v.to_le_bytes());
        }
        bmp.extend([1, 0, 32, 0]);
        bmp.extend([0u8; 24]);
        bmp.extend(vec![0x80u8; (w * h * 4) as usize]);
        let jpeg = shrink(&bmp, 1000).unwrap();
        assert_eq!(size_of_jpeg(&jpeg), (32, 16));
        let tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let len = (2 + 6 + tiff.len()) as u16;
        let rotated = [&jpeg[..2], &[0xFF, 0xE1], &len.to_be_bytes(), b"Exif\0\0", tiff, &jpeg[2..]].concat();
        assert_eq!(size_of_jpeg(&shrink(&rotated, 1000).unwrap()), (16, 32));
        assert_eq!(size_of_jpeg(&shrink(&rotated, 16).unwrap()), (8, 16));
    }

    /// クラウドに送る画像から EXIF が落ちること
    #[cfg(windows)]
    #[test]
    fn shrink_removes_exif() {
        // 1×1 の PNG に eXIf は持たせられないので、作り直した JPEG に EXIF がないことを見る
        let png = include_bytes!("../assets/icon.png");
        let jpeg = shrink(png, MAX_EDGE).unwrap();
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));
        assert!(!jpeg.windows(4).any(|w| w == b"Exif"));
    }
}
