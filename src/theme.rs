//! 色のパターン。背景の色味と、選択・主ボタンの色を組で切り替える。
//! どの画面からも同じ色を引けるように、選んでいる番号を1つだけ持つ。

use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Theme {
    /// 設定ファイルに書く名前
    pub id: &'static str,
    pub label: &'static str,
    /// 明るい地に濃い字のテーマ
    pub is_light: bool,
    /// Mica に重ねる色（0xRRGGBB）
    pub base: u32,
    /// ペイン
    pub panel: u32,
    /// 浮いた面（案・下段・チップ）
    pub raised: u32,
    /// プレビューの外周
    pub well: u32,
    /// 主ボタン・選択中
    pub accent: u32,
    /// 縁や点に使う色
    pub light: u32,
}

const fn dark(id: &'static str, label: &'static str, base: u32, panel: u32, raised: u32, well: u32, accent: u32, light: u32) -> Theme {
    Theme { id, label, is_light: false, base, panel, raised, well, accent, light }
}

const fn bright(id: &'static str, label: &'static str, base: u32, panel: u32, raised: u32, well: u32, accent: u32) -> Theme {
    Theme { id, label, is_light: true, base, panel, raised, well, accent, light: accent }
}

pub const THEMES: [Theme; 5] = [
    dark("kon", "紺", 0x14161a, 0x1e2024, 0x26282c, 0x222428, 0x4c8dff, 0x7aaaff),
    dark("sumi", "墨", 0x161616, 0x202020, 0x282828, 0x242424, 0x4c8dff, 0x7aaaff),
    dark("fuji", "藤", 0x191324, 0x231d2e, 0x2b2536, 0x272132, 0x8b5cf6, 0xa78bfa),
    bright("shiro", "白", 0xe9ecf1, 0xf7f8fa, 0xffffff, 0xe3e6ec, 0x2563eb),
    bright("kinari", "和紙", 0xece6d8, 0xf8f5ed, 0xfffdf8, 0xe6e0d1, 0xa65e2e),
];
static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// 名前で選ぶ（知らない名前は最初のもの）
pub fn select(id: &str) {
    CURRENT.store(THEMES.iter().position(|t| t.id == id).unwrap_or(0), Ordering::Relaxed);
}

pub fn current() -> &'static Theme {
    &THEMES[CURRENT.load(Ordering::Relaxed).min(THEMES.len() - 1)]
}

/// 0xRRGGBB に透け具合を足して 0xRRGGBBAA にする
pub const fn alpha(rgb: u32, a: u8) -> u32 {
    (rgb << 8) | a as u32
}

/// 抽出した言葉の色（0=日付、1=種別、2=議題、3=組織・名称）。項目を見分けるための色なので、色のパターンを変えても変わらない。
/// 本文とファイル名は淡い下地に濃い字、チップは点だけに使う
pub const KEY_COLORS: [u32; 4] = [0xb9d2f5, 0xbfe3c8, 0xf2dfb3, 0xf3c6d8];
pub const KEY_INK: [u32; 4] = [0x143a73, 0x17532c, 0x62480a, 0x7d2249];
/// 暗い地の上（リネーム案）では、薄い下地に明るい字と下線
pub const KEY_LINE: [u32; 4] = [0x60a5fa, 0x4ade80, 0xfacc15, 0xf472b6];
pub const KEY_TEXT: [u32; 4] = [0x93c5fd, 0x86efac, 0xfde047, 0xf9a8d4];

/// リネーム案の言葉の色（下地 0xRRGGBBAA、字、下線 0xRRGGBBAA）
pub fn proposal_mark(n: usize) -> (u32, u32, u32) {
    if !current().is_light {
        return (alpha(KEY_LINE[n], 0x2e), KEY_TEXT[n], alpha(KEY_LINE[n], 0xff));
    }
    // 和紙の地では、黄は琥珀寄り、青はくすませて、地に埋もれたり浮いたりしないようにする
    match (current().id, n) {
        ("kinari", 0) => (0x3b82f624, 0x1e4e79, 0x4a7ba7b3),
        ("kinari", 2) => (0xd9770629, 0x92400e, 0xd97706b3),
        _ => (alpha(KEY_COLORS[n], 0xff), KEY_INK[n], alpha(KEY_LINE[n], 0xb3)),
    }
}

/// 「確認待ち」や拡張子の小さな札（下地、枠 0xRRGGBBAA と、字）
pub fn tag() -> (u32, u32, u32) {
    match (current().is_light, current().id) {
        (false, _) => (veil(0x12), 0xc3cad540, 0xc3cad5),
        (true, "kinari") => (0xeae3d5ff, 0x5c442a1f, 0x5c5346),
        (true, _) => (0xf1f5f9ff, 0x0f172a1a, 0x475569),
    }
}

/// 確度の字の色（高い、ふつう）
pub fn score_colors() -> (u32, u32) {
    match (current().is_light, current().id) {
        (false, _) => (0x5eead4, muted()),
        (true, "kinari") => (0x2e6f65, 0x78716c),
        (true, _) => (0x0f766e, 0x64748b),
    }
}

/// プレビューのページの枠線
pub fn page_edge() -> u32 {
    match (current().is_light, current().id) {
        (false, _) => veil(0x14),
        (true, "kinari") => 0x5c442a1f,
        (true, _) => 0x0f172a14,
    }
}

/// 地に重ねる薄い色。暗いテーマは白、明るいテーマは地の色味に合わせた濃い色を控えめに重ねる。
/// 和紙に黒を重ねると灰色に濁るので、茶を使う
pub fn veil(a: u8) -> u32 {
    let tint = match (current().is_light, current().id) {
        (false, _) => return alpha(0xffffff, a),
        (true, "kinari") => 0x8a6a3c,
        (true, _) => 0x0f172a,
    };
    alpha(tint, (a as u32 * 7 / 10) as u8)
}

/// 文字
pub fn ink() -> u32 {
    if current().is_light { 0x1f2329 } else { 0xe8eaed }
}

/// 控えめな文字
pub fn muted() -> u32 {
    if current().is_light { 0x5f6673 } else { 0x9ca5b3 }
}

/// 罫線
pub fn hairline() -> u32 {
    veil(0x14)
}

/// 入力欄の地
pub fn inset() -> u32 {
    if current().is_light { 0xffffffff } else { 0x0000002e }
}

/// 暗い地を前提に選んだ色を、明るいテーマでは読める濃さにする
pub fn shade(rgb: u32) -> u32 {
    if !current().is_light {
        return rgb;
    }
    [16, 8, 0].iter().fold(0, |out, s| out | ((((rgb >> s) & 0xff) * 55 / 100) << s))
}

/// 注意（琥珀）
pub fn warn() -> u32 {
    if current().is_light { 0xa15c00 } else { 0xf59e0b }
}

/// 失敗
pub fn bad() -> u32 {
    if current().is_light { 0xc0262d } else { 0xf87171 }
}