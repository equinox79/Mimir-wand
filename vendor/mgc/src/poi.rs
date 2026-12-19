//! 有名 POI の名前 → 座標（Wikidata 由来、CC0）。市区町村データ（mgc.bin）とは別ファイル（mgc-poi.bin）。
//!
//! 形式 version 1（リトルエンディアン）:
//! ```text
//! header 48B:  0 magic "MGP\0"  4 version u16  8 n_entries u32  12 n_keys u32
//!             16 off_entries  20 off_keys  24 off_strings  28 file_len
//!             32 attribution(strings相対) u32  36 取得日 yyyymmdd u32
//! entry 20B:  lat i32 / lon i32（1e-5度）/ rank u32（Wikipedia言語版数）/ name(strings相対) u32 / qid u32
//!             rank の降順に並べる
//! key 8B:     key(strings相対) u32 / entry番号 u32。key のバイト列昇順
//! strings:    u16 長 + UTF-8
//! ```
//! key は [`normalize`] 済みの名前と別名。検索は二分探索で完全一致＋前方一致。

use crate::{rd_i32, rd_u16, rd_u32, Backing, Error};
use memmap2::Mmap;
use std::{fs::File, path::Path};

pub const POI_MAGIC: [u8; 4] = *b"MGP\0";
pub const POI_VERSION: u16 = 1;
pub const POI_HEADER_LEN: usize = 48;
pub const POI_ENTRY_REC: usize = 20;
pub const POI_KEY_REC: usize = 8;
/// POI 座標の量子化倍率（1e-5度 ≒ 1m）
pub const POI_Q: f64 = 1e5;

/// 検索キーの正規化：全角英数記号→半角、英字は小文字、空白・中点・ハイフンを除去
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let c = match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        };
        if c.is_whitespace() || matches!(c, '・' | '･' | '·' | '-' | '‐') {
            continue;
        }
        out.extend(c.to_lowercase());
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct PoiHit<'a> {
    pub name: &'a str,
    pub lat: f64,
    pub lon: f64,
    /// 有名さ（Wikipedia の言語版数）。大きいほど有名
    pub rank: u32,
    /// Wikidata の項目番号（Q の数字部分）
    pub qid: u32,
    /// 名前（別名含む）が完全一致した
    pub exact: bool,
}

struct Header {
    n_entries: u32,
    n_keys: u32,
    entries: usize,
    keys: usize,
    strings: usize,
    attr: u32,
    date: u32,
}

pub struct Poi {
    data: Backing,
    h: Header,
}

impl Poi {
    pub fn open(path: impl AsRef<Path>) -> Result<Poi, Error> {
        let f = File::open(path)?;
        // SAFETY: 読み取り専用。Geo::open と同じ前提。
        let m = unsafe { Mmap::map(&f)? };
        Poi::new(Backing::Map(m))
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Poi, Error> {
        Poi::new(Backing::Owned(bytes))
    }

    fn new(data: Backing) -> Result<Poi, Error> {
        let b = data.bytes();
        let u = |o| rd_u32(b, o).ok_or(Error::Format("truncated header"));
        if b.len() < POI_HEADER_LEN || b[0..4] != POI_MAGIC {
            return Err(Error::Format("bad magic"));
        }
        if rd_u16(b, 4) != Some(POI_VERSION) {
            return Err(Error::Format("unsupported version"));
        }
        let h = Header {
            n_entries: u(8)?,
            n_keys: u(12)?,
            entries: u(16)? as usize,
            keys: u(20)? as usize,
            strings: u(24)? as usize,
            attr: u(32)?,
            date: u(36)?,
        };
        let len = b.len() as u64;
        if u(28)? as u64 != len {
            return Err(Error::Format("file length mismatch"));
        }
        let fits = |off: usize, n: u64| off as u64 + n <= len;
        if !fits(h.entries, h.n_entries as u64 * POI_ENTRY_REC as u64)
            || !fits(h.keys, h.n_keys as u64 * POI_KEY_REC as u64)
            || !fits(h.strings, 0)
        {
            return Err(Error::Format("section out of range"));
        }
        Ok(Poi { data, h })
    }

    fn bytes(&self) -> &[u8] {
        self.data.bytes()
    }

    pub fn len(&self) -> u32 {
        self.h.n_entries
    }

    pub fn is_empty(&self) -> bool {
        self.h.n_entries == 0
    }

    /// データ取得日（yyyymmdd）
    pub fn retrieved(&self) -> u32 {
        self.h.date
    }

    /// 出典表示（CC0 だが、由来の明示として表示を推奨）
    pub fn attribution(&self) -> &str {
        self.string(self.h.attr).unwrap_or("")
    }

    fn string(&self, off: u32) -> Option<&str> {
        let b = self.bytes();
        let p = self.h.strings.checked_add(off as usize)?;
        let len = rd_u16(b, p)? as usize;
        std::str::from_utf8(b.get(p + 2..p + 2 + len)?).ok()
    }

    fn key_at(&self, i: u32) -> Option<(&[u8], u32)> {
        let b = self.bytes();
        let o = self.h.keys + i as usize * POI_KEY_REC;
        let p = self.h.strings.checked_add(rd_u32(b, o)? as usize)?;
        let len = rd_u16(b, p)? as usize;
        Some((b.get(p + 2..p + 2 + len)?, rd_u32(b, o + 4)?))
    }

    fn hit(&self, entry: u32, exact: bool) -> Option<PoiHit<'_>> {
        if entry >= self.h.n_entries {
            return None;
        }
        let b = self.bytes();
        let o = self.h.entries + entry as usize * POI_ENTRY_REC;
        Some(PoiHit {
            name: self.string(rd_u32(b, o + 12)?)?,
            lat: rd_i32(b, o)? as f64 / POI_Q,
            lon: rd_i32(b, o + 4)? as f64 / POI_Q,
            rank: rd_u32(b, o + 8)?,
            qid: rd_u32(b, o + 16)?,
            exact,
        })
    }

    /// 名前検索。完全一致を先に、続いて前方一致。それぞれ rank の高い順。最大 `limit` 件。
    pub fn search(&self, query: &str, limit: usize) -> Vec<PoiHit<'_>> {
        let q = normalize(query);
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }
        let q = q.as_bytes();
        // 下限二分探索
        let (mut lo, mut hi) = (0u32, self.h.n_keys);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.key_at(mid) {
                Some((k, _)) if k < q => lo = mid + 1,
                Some(_) => hi = mid,
                None => return Vec::new(),
            }
        }
        let mut found: Vec<(u32, bool)> = Vec::new();
        let mut i = lo;
        while i < self.h.n_keys {
            let Some((k, entry)) = self.key_at(i) else {
                break;
            };
            if !k.starts_with(q) {
                break;
            }
            found.push((entry, k == q));
            i += 1;
        }
        // 同じ項目は完全一致を優先して 1 件に。entry 番号が小さいほど rank が高い
        found.sort_by_key(|&(e, exact)| (e, !exact));
        found.dedup_by_key(|&mut (e, _)| e);
        found.sort_by_key(|&(e, exact)| (!exact, e));
        found
            .into_iter()
            .take(limit)
            .filter_map(|(e, exact)| self.hit(e, exact))
            .collect()
    }
}
