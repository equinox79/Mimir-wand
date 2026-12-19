//! 設定の保存と読み込み（%APPDATA%\mimir-wand\settings.json）と、ウィンドウへの反映

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Window, WindowBackgroundAppearance};
use serde::{Deserialize, Serialize};

use crate::naming::Reader;

/// Mica が使えない Windows（10 など）では、背景を透かさない
static NO_MICA: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Engine {
    /// アプリに内蔵のモデル（llama.cpp）
    Builtin,
    /// この PC の Ollama
    Ollama,
    /// claude CLI（中身がクラウドに送られる）
    Claude,
    /// agy（Antigravity CLI。中身がクラウドに送られる）
    Agy,
}

impl Engine {
    pub const ALL: [Engine; 4] = [Engine::Builtin, Engine::Ollama, Engine::Claude, Engine::Agy];

    pub fn label(self) -> &'static str {
        match self {
            Engine::Builtin => "内蔵モデル",
            Engine::Ollama => "Ollama",
            Engine::Claude => "Claude CLI",
            Engine::Agy => "agy",
        }
    }

    pub fn note(self) -> &'static str {
        if self.cloud() { "クラウド（送信・利用枠あり）" } else { "この PC の中だけ" }
    }

    pub fn cloud(self) -> bool {
        matches!(self, Engine::Claude | Engine::Agy)
    }

    /// この PC で使えるか（Ollama は、入っていなくても案内を出すために常に選べる）
    pub fn available(self) -> bool {
        match self {
            Engine::Builtin | Engine::Ollama => true,
            Engine::Claude => crate::claude::available(),
            Engine::Agy => crate::agy::available(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub engine: Engine,
    /// claude CLI で使うモデル
    pub claude_model: String,
    /// agy で使うモデル（空なら CLI の初期設定）
    pub agy_model: String,
    /// 内蔵モデルの種類
    pub builtin_model: String,
    /// 利用者が文章で書いたルール（ローカルのモデルに渡す）
    pub rules: Vec<String>,
    /// 初回のウィザードを終えたか
    pub setup_done: bool,
    pub model: String,
    pub ollama_url: String,
    /// 色のパターン（theme::THEMES の id）
    pub theme: String,
    /// 背景に重ねる色の濃さ（%）
    pub opacity: u8,
    /// 一括適用で改名する最低の確度（%）
    pub min_score: u8,
    pub always_on_top: bool,
    /// ファイルを読み込んでいないときに、mimir くんの絵を出す
    pub show_mascot: bool,
    /// モデルの読み込みにかかった秒数（読み取り方ごと。次の目安に出す）
    pub load_secs: std::collections::BTreeMap<String, u32>,
    /// 出した案と決め方を手元に記録する（ルールを育てる材料）
    pub record: bool,
    /// 起動時に新しい版を確かめる（GitHub に接続するので、初期はオフ）
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine: Engine::Ollama,
            claude_model: "sonnet".into(),
            agy_model: String::new(),
            builtin_model: crate::builtin::MODELS[0].id.into(),
            setup_done: false,
            rules: Vec::new(),
            model: "qwen3.5:9b".into(),
            ollama_url: "http://localhost:11434".into(),
            theme: crate::theme::THEMES[0].id.into(),
            opacity: 72,
            min_score: 70,
            always_on_top: false,
            show_mascot: true,
            load_secs: Default::default(),
            record: true,
            check_updates: false,
        }
    }
}

fn path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("mimir-wand").join("settings.json"))
}

impl Settings {
    pub fn claude_reader(&self) -> Reader {
        Reader::Claude { model: self.claude_model.clone() }
    }

    pub fn agy_reader(&self) -> Reader {
        Reader::Agy { model: self.agy_model.clone() }
    }

    /// ふだんの読み取りに使うもの
    pub fn reader(&self) -> Reader {
        match self.engine {
            Engine::Builtin => Reader::Builtin { model: self.builtin_model.clone() },
            Engine::Ollama => Reader::Ollama { model: self.model.clone(), url: self.ollama_url.clone() },
            Engine::Claude => self.claude_reader(),
            Engine::Agy => self.agy_reader(),
        }
    }

    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    /// 背景の色（0xRRGGBBAA）
    pub fn background(&self) -> u32 {
        let percent = if NO_MICA.load(Ordering::Relaxed) { 100 } else { self.opacity.min(100) as u32 };
        crate::theme::alpha(crate::theme::current().base, (percent * 255 / 100) as u8)
    }
}

#[cfg(windows)]
fn hwnd(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

#[cfg(windows)]
fn dwm(window: &Window, attribute: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE, value: i32) -> bool {
    use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let Some(hwnd) = hwnd(window) else { return false };
    unsafe { DwmSetWindowAttribute(hwnd, attribute, (&value as *const i32).cast(), size_of::<i32>() as u32).is_ok() }
}

/// 背景を Mica にする
pub fn apply_backdrop(window: &Window) {
    #[cfg(windows)]
    {
        use windows::Win32::Graphics::Dwm::{DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
        // 窓の縁と Mica を、テーマの明暗に合わせる
        dwm(window, DWMWA_USE_IMMERSIVE_DARK_MODE, !crate::theme::current().is_light as i32);
        // この指定を受け付けない Windows では Mica が出ない
        NO_MICA.store(!dwm(window, DWMWA_SYSTEMBACKDROP_TYPE, 2), Ordering::Relaxed);
    }
    let mica = !NO_MICA.load(Ordering::Relaxed);
    window.set_background_appearance(if mica { WindowBackgroundAppearance::MicaBackdrop } else { WindowBackgroundAppearance::Opaque });
}

/// ウィンドウを常に最前面にする/戻す
pub fn set_always_on_top(window: &Window, on: bool) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
        };
        if let Some(hwnd) = hwnd(window) {
            let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
            unsafe {
                let _ = SetWindowPos(hwnd, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (window, on);
    }
}
