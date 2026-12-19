//! assets/icon.ico を exe に埋め込む。
//! GPUI はリソース番号 1 のアイコンを窓に使うので、その番号で .res を書いてリンカーに渡す。

use std::path::PathBuf;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn entry(res: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes()); // ヘッダーの長さ
    for v in [0xFFFF, kind, 0xFFFF, id] {
        res.extend(u16::to_le_bytes(v));
    }
    res.extend(0u32.to_le_bytes()); // DataVersion
    res.extend(0x1030u16.to_le_bytes()); // MemoryFlags
    res.extend(0x0409u16.to_le_bytes()); // 言語
    res.extend([0u8; 8]); // Version, Characteristics
    res.extend(data);
    res.resize(res.len().next_multiple_of(4), 0);
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = std::fs::read("assets/icon.ico").expect("assets/icon.ico がありません");
    let u16_at = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes([ico[at], ico[at + 1], ico[at + 2], ico[at + 3]]) as usize;

    // 先頭は空のエントリ
    let mut res = Vec::new();
    res.extend(0u32.to_le_bytes());
    res.extend(32u32.to_le_bytes());
    for v in [0xFFFFu16, 0, 0xFFFF, 0] {
        res.extend(v.to_le_bytes());
    }
    res.extend([0u8; 16]);

    let count = u16_at(4);
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let dir = 6 + 16 * i as usize;
        let (len, offset) = (u32_at(dir + 8), u32_at(dir + 12));
        entry(&mut res, RT_ICON, i + 1, &ico[offset..offset + len]);
        // グループの項目は .ico の項目の位置を番号に置き換えたもの
        group.extend(&ico[dir..dir + 12]);
        group.extend((i + 1).to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, 1, &group);

    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("icon.res");
    std::fs::write(&out, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
