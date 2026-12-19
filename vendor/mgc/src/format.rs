//! mgc.bin のバイナリ形式（version 1、リトルエンディアン）
//!
//! ```text
//! [header 80B][munis][poly index][poly data][grid][boundary lists][strings]
//! ```
//!
//! header（オフセットは全てファイル先頭から。strings 内参照のみ strings 先頭からの相対）
//! ```text
//!  0 magic "MGC\0"      4 version u16     6 flags u16
//!  8 data_year u32     12 origin_lat i32 16 origin_lon i32   (1e-4度単位)
//! 20 cell i32          24 cols u32       28 rows u32
//! 32 n_munis u32       36 n_polys u32    40 attribution(strings相対) u32
//! 44 off_strings       48 off_munis      52 off_pidx
//! 56 off_pdata         60 off_grid       64 off_blist     68 file_len
//! 72 border_q u32（borderline とみなす最寄り辺までの距離。1e-4度単位。0なら10）
//! ```
//! muni 記録(16B): code[8](0詰め) / prefecture(strings相対 u32) / name(strings相対 u32)
//!   version 2 は code が 8 バイトを超えるデータ用で、code[8] の代わりに code(strings相対 u32) + 予約 u32(0)。
//!   ほかは version 1 と同じ。8 バイトに収まるデータは version 1 で出力する
//! poly 索引(24B): muni u32 / bbox(min_lat,min_lon,max_lat,max_lon i32) / data(pdata相対 u32)
//! poly data: varint n_rings, 各リング: varint n、(lat,lon) を zigzag varint の差分で n 点（閉じ点なし）
//! grid: rows*cols 個の u32。行0が南端。NONE_CELL=範囲外/海、BOUNDARY_BIT 付き=境界セル(blist番号)、他=muni番号
//! blist: u32 n_lists、(n_lists+1) 個の u32 オフセット（ids 配列への要素単位）、続いて poly id の u32 配列
//! strings: u16 長 + UTF-8

pub const MAGIC: [u8; 4] = *b"MGC\0";
pub const VERSION: u16 = 1;
/// code を strings に置く版（8 バイトを超える code を持つデータ）
pub const VERSION_LONG_CODE: u16 = 2;
pub const HEADER_LEN: usize = 80;
pub const MUNI_REC: usize = 16;
pub const POLY_REC: usize = 24;

pub const NONE_CELL: u32 = 0xFFFF_FFFF;
pub const BOUNDARY_BIT: u32 = 0x8000_0000;

/// 座標の量子化倍率（1e-4度 ≒ 約10m）
pub const Q: f64 = 1e4;

pub fn zigzag(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

pub fn unzigzag(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

pub fn put_varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}
