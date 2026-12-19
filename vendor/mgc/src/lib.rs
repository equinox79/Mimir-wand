//! mgc: micro geo coder。座標 → 市区町村の読み取り専用逆ジオコーダ。
//!
//! データは mmap で開く。ネットワークなし・書き込みなし。

pub mod format;
pub mod poi;
pub mod set;
pub use set::{GeoSet, Level, SetHit};

pub use poi::{Poi, PoiHit};

use format::*;
use memmap2::Mmap;
use std::{fmt, fs::File, io, path::Path};

/// 境界セル内で、どのポリゴンにも入らなかった点を最寄りに寄せる許容量（約200m）
const FALLBACK_Q: f64 = 18.0;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Format(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::Format(m) => write!(f, "invalid mgc data: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// 判定結果。文字列はデータファイルを直接参照する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Muni<'a> {
    pub code: &'a str,
    pub prefecture: &'a str,
    pub name: &'a str,
    /// 境界付近（簡略化誤差の帯域）。UI では「〜付近」と表示する想定。
    pub borderline: bool,
}

/// 緯度の 1e-4 度あたりのメートル数（約）。最寄り検索の距離の換算に使う
const M_PER_Q: f64 = 11.1;

/// 最寄り検索 `Geo::lookup_near` の結果
#[derive(Debug, Clone, PartialEq)]
pub struct Near<'a> {
    pub muni: Muni<'a>,
    /// 最寄りのポリゴンの辺までの距離（m、約）。ポリゴンの中（境界付近を含む）は 0
    pub distance_m: f64,
}

pub(crate) enum Backing {
    Map(Mmap),
    Owned(Vec<u8>),
}

impl Backing {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Backing::Map(m) => &m[..],
            Backing::Owned(v) => &v[..],
        }
    }
}

struct Header {
    data_year: u32,
    origin_lat: i32,
    origin_lon: i32,
    cell: i32,
    cols: u32,
    rows: u32,
    n_munis: u32,
    n_polys: u32,
    attr: u32,
    strings: usize,
    munis: usize,
    pidx: usize,
    pdata: usize,
    grid: usize,
    blist: usize,
    n_lists: u32,
    /// borderline とみなす最寄り辺までの距離（1e-4度単位）
    border_q: u32,
    /// version 2（code を strings に置く）
    long_code: bool,
}

pub struct Geo {
    data: Backing,
    h: Header,
}

pub(crate) fn rd_u16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(o..o.checked_add(2)?)?.try_into().ok()?,
    ))
}
pub(crate) fn rd_u32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(o..o.checked_add(4)?)?.try_into().ok()?,
    ))
}
pub(crate) fn rd_i32(b: &[u8], o: usize) -> Option<i32> {
    rd_u32(b, o).map(|v| v as i32)
}

impl Header {
    fn parse(b: &[u8]) -> Result<Header, Error> {
        let u = |o| rd_u32(b, o).ok_or(Error::Format("truncated header"));
        if b.len() < HEADER_LEN || b[0..4] != MAGIC {
            return Err(Error::Format("bad magic"));
        }
        let long_code = match rd_u16(b, 4) {
            Some(VERSION) => false,
            Some(VERSION_LONG_CODE) => true,
            _ => return Err(Error::Format("unsupported version")),
        };
        let len = b.len() as u64;
        let h = Header {
            long_code,
            data_year: u(8)?,
            origin_lat: u(12)? as i32,
            origin_lon: u(16)? as i32,
            cell: u(20)? as i32,
            cols: u(24)?,
            rows: u(28)?,
            n_munis: u(32)?,
            n_polys: u(36)?,
            attr: u(40)?,
            strings: u(44)? as usize,
            munis: u(48)? as usize,
            pidx: u(52)? as usize,
            pdata: u(56)? as usize,
            grid: u(60)? as usize,
            blist: u(64)? as usize,
            n_lists: 0,
            border_q: match u(72)? {
                0 => 10,
                v => v,
            },
        };
        if u(68)? as u64 != len {
            return Err(Error::Format("file length mismatch"));
        }
        if h.cell <= 0 || h.cols == 0 || h.rows == 0 {
            return Err(Error::Format("bad grid"));
        }
        let fits = |off: usize, n: u64| off as u64 + n <= len;
        if !fits(h.munis, h.n_munis as u64 * MUNI_REC as u64)
            || !fits(h.pidx, h.n_polys as u64 * POLY_REC as u64)
            || !fits(h.grid, h.cols as u64 * h.rows as u64 * 4)
            || !fits(h.pdata, 0)
            || !fits(h.strings, 0)
            || !fits(h.blist, 4)
        {
            return Err(Error::Format("section out of range"));
        }
        let n_lists = rd_u32(b, h.blist).ok_or(Error::Format("blist"))?;
        if !fits(h.blist, 4 + (n_lists as u64 + 1) * 4) {
            return Err(Error::Format("blist out of range"));
        }
        Ok(Header { n_lists, ..h })
    }
}

struct PolyRec {
    muni: u32,
    min_lat: i32,
    min_lon: i32,
    max_lat: i32,
    max_lon: i32,
    data: u32,
}

type Ring = Vec<(i32, i32)>; // (lat, lon)

struct Cur<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Cur<'_> {
    fn varint(&mut self) -> Option<u32> {
        let mut v = 0u32;
        let mut shift = 0;
        loop {
            if shift > 28 {
                return None;
            }
            let byte = *self.b.get(self.pos)?;
            self.pos += 1;
            v |= ((byte & 0x7F) as u32) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
            shift += 7;
        }
    }
}

fn inside(rings: &[Ring], lat: f64, lon: f64) -> bool {
    let mut c = false;
    for r in rings {
        let n = r.len();
        if n == 0 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let (yi, xi) = (r[i].0 as f64, r[i].1 as f64);
            let (yj, xj) = (r[j].0 as f64, r[j].1 as f64);
            if (yi > lat) != (yj > lat) && lon < (xj - xi) * (lat - yi) / (yj - yi) + xi {
                c = !c;
            }
            j = i;
        }
    }
    c
}

/// 点と線分の距離（緯度の量子化単位。経度は kx で補正）
fn seg_dist(p: (f64, f64), a: (i32, i32), b: (i32, i32), kx: f64) -> f64 {
    let (py, px) = (p.0, p.1 * kx);
    let (ay, ax) = (a.0 as f64, a.1 as f64 * kx);
    let (by, bx) = (b.0 as f64, b.1 as f64 * kx);
    let (dy, dx) = (by - ay, bx - ax);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0)
    };
    let (cy, cx) = (ay + t * dy, ax + t * dx);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

impl Geo {
    /// mmap で開く。
    pub fn open(path: impl AsRef<Path>) -> Result<Geo, Error> {
        let f = File::open(path)?;
        // SAFETY: 読み取り専用。ファイルを開いている間に他プロセスが
        // 切り詰めない前提（データは配布物として扱う）。
        let m = unsafe { Mmap::map(&f)? };
        Geo::new(Backing::Map(m))
    }

    /// メモリ上のバイト列から開く（テスト・組み込み用）。
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Geo, Error> {
        Geo::new(Backing::Owned(bytes))
    }

    fn new(data: Backing) -> Result<Geo, Error> {
        let h = Header::parse(match &data {
            Backing::Map(m) => &m[..],
            Backing::Owned(v) => &v[..],
        })?;
        Ok(Geo { data, h })
    }

    fn bytes(&self) -> &[u8] {
        match &self.data {
            Backing::Map(m) => &m[..],
            Backing::Owned(v) => &v[..],
        }
    }

    pub fn data_year(&self) -> u32 {
        self.h.data_year
    }

    pub fn muni_count(&self) -> u32 {
        self.h.n_munis
    }

    /// 出典・加工表示。組み込み側で必ず表示すること。
    pub fn attribution(&self) -> &str {
        self.string(self.h.attr).unwrap_or("")
    }

    /// 座標 → 市区町村。海上・範囲外は None。
    ///
    /// 座標は十進法の度で、緯度、経度の順（北・東が正）。測地系は JGD2011（WGS84 の値はそのまま使える。
    /// 旧日本測地系 Tokyo Datum の値は、東京付近で約 450m ずれるので、変換してから渡すこと）。
    /// 内部では 1e-4 度（約 11m）に丸める。NaN・無限大は None。
    pub fn lookup(&self, lat: f64, lon: f64) -> Option<Muni<'_>> {
        if !lat.is_finite() || !lon.is_finite() {
            return None;
        }
        let h = &self.h;
        let (qlat, qlon) = ((lat * Q).round(), (lon * Q).round());
        let fy = (qlat - h.origin_lat as f64) / h.cell as f64;
        let fx = (qlon - h.origin_lon as f64) / h.cell as f64;
        if fy < 0.0 || fx < 0.0 {
            return None;
        }
        let (row, col) = (fy as u32, fx as u32);
        if row >= h.rows || col >= h.cols {
            return None;
        }
        let b = self.bytes();
        let idx = row as usize * h.cols as usize + col as usize;
        let cell = rd_u32(b, h.grid + idx * 4)?;
        if cell == NONE_CELL {
            return None;
        }
        if cell & BOUNDARY_BIT == 0 {
            return self.muni(cell, false);
        }
        self.resolve_boundary(cell & !BOUNDARY_BIT, qlat, qlon)
    }

    /// 座標 → 市区町村。`lookup` で見つからない点（海・湖・川などの水域）は、
    /// `max_m` メートル以内で最寄りのポリゴンを探し、その市区町村を `borderline = true`（「付近」）で返す。
    /// ポリゴンの中なら距離 0 で `lookup` と同じ結果。`max_m` 以内にポリゴンがなければ None。
    pub fn lookup_near(&self, lat: f64, lon: f64, max_m: f64) -> Option<Near<'_>> {
        if let Some(muni) = self.lookup(lat, lon) {
            return Some(Near {
                muni,
                distance_m: 0.0,
            });
        }
        if !lat.is_finite() || !lon.is_finite() || max_m.is_nan() || max_m <= 0.0 {
            return None;
        }
        self.nearest(lat, lon, max_m)
    }

    /// グリッドのセルを、点のあるセルから外側へ 1 周ずつ広げ、境界セルのポリゴンの辺までの最短距離を探す。
    /// 次の 1 周より近いものは見つからないとわかった時点で打ち切る。
    fn nearest(&self, lat: f64, lon: f64, max_m: f64) -> Option<Near<'_>> {
        let h = &self.h;
        let b = self.bytes();
        let (qlat, qlon) = ((lat * Q).round(), (lon * Q).round());
        let kx = (qlat / Q).to_radians().cos();
        let max_q = max_m / M_PER_Q;
        let cell = h.cell as f64;
        // 1 セルの最小の幅（経度方向は kx で縮む）
        let cell_min = cell * kx.max(0.2);
        let rmax = ((max_q / cell_min).ceil() as i64 + 1).min(h.rows.max(h.cols) as i64);
        let fy = ((qlat - h.origin_lat as f64) / cell).floor() as i64;
        let fx = ((qlon - h.origin_lon as f64) / cell).floor() as i64;
        if fy < -rmax - 1
            || fx < -rmax - 1
            || fy > h.rows as i64 + rmax
            || fx > h.cols as i64 + rmax
        {
            return None;
        }
        let offs = h.blist + 4;
        let ids = offs + (h.n_lists as usize + 1) * 4;
        let mut best: Option<(f64, u32)> = None; // 辺までの距離と、そのポリゴンの市区町村
        let mut seen: std::collections::HashSet<u32> = std::collections::HashSet::new();
        for r in 0..=rmax {
            for row in fy - r..=fy + r {
                if row < 0 || row >= h.rows as i64 {
                    continue;
                }
                let edge_row = (row - fy).abs() == r;
                let step = if edge_row { 1 } else { (2 * r).max(1) };
                let mut col = fx - r;
                while col <= fx + r {
                    if col >= 0 && col < h.cols as i64 {
                        let idx = row as usize * h.cols as usize + col as usize;
                        let c = rd_u32(b, h.grid + idx * 4)?;
                        if c != NONE_CELL && c & BOUNDARY_BIT != 0 {
                            let list = (c & !BOUNDARY_BIT) as usize;
                            if list < h.n_lists as usize {
                                let s = rd_u32(b, offs + list * 4)? as usize;
                                let e = rd_u32(b, offs + (list + 1) * 4)? as usize;
                                for i in s..e {
                                    let pid = rd_u32(b, ids + i * 4)?;
                                    if !seen.insert(pid) {
                                        continue;
                                    }
                                    let rec = self.poly_rec(pid)?;
                                    // 外接矩形までの距離が、いまの最良以上なら辺を調べるまでもない
                                    let dy = (rec.min_lat as f64 - qlat)
                                        .max(qlat - rec.max_lat as f64)
                                        .max(0.0);
                                    let dx = ((rec.min_lon as f64 - qlon)
                                        .max(qlon - rec.max_lon as f64)
                                        .max(0.0))
                                        * kx;
                                    let lower = dy.hypot(dx);
                                    let bound = best.map_or(max_q, |(d, _)| d.min(max_q));
                                    if lower > bound {
                                        continue;
                                    }
                                    for ring in self.rings(&rec)? {
                                        let n = ring.len();
                                        for k in 0..n {
                                            let d = seg_dist(
                                                (qlat, qlon),
                                                ring[k],
                                                ring[(k + 1) % n],
                                                kx,
                                            );
                                            if best.is_none_or(|(bd, _)| d < bd) {
                                                best = Some((d, rec.muni));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    col += step;
                }
            }
            // 次の 1 周のセルは、少なくとも r セル分は離れている
            if let Some((d, _)) = best {
                if d <= r as f64 * cell_min {
                    break;
                }
            }
        }
        let (d, m) = best.filter(|&(d, _)| d <= max_q)?;
        Some(Near {
            muni: self.muni(m, true)?,
            distance_m: d * M_PER_Q,
        })
    }

    fn resolve_boundary(&self, list: u32, qlat: f64, qlon: f64) -> Option<Muni<'_>> {
        let h = &self.h;
        let b = self.bytes();
        if list >= h.n_lists {
            return None;
        }
        let offs = h.blist + 4;
        let ids = offs + (h.n_lists as usize + 1) * 4;
        let s = rd_u32(b, offs + list as usize * 4)? as usize;
        let e = rd_u32(b, offs + (list as usize + 1) * 4)? as usize;

        let kx = (qlat / Q).to_radians().cos();
        let mut best: Option<(f64, u32)> = None; // 最寄りの辺までの距離と、そのポリゴンの市区町村
        let mut hit: Option<u32> = None;
        for i in s..e {
            let pid = rd_u32(b, ids + i * 4)?;
            let rec = self.poly_rec(pid)?;
            let rings = self.rings(&rec)?;
            let in_bbox = qlat >= rec.min_lat as f64
                && qlat <= rec.max_lat as f64
                && qlon >= rec.min_lon as f64
                && qlon <= rec.max_lon as f64;
            if hit.is_none() && in_bbox && inside(&rings, qlat, qlon) {
                hit = Some(rec.muni);
            }
            for r in &rings {
                let n = r.len();
                for k in 0..n {
                    let d = seg_dist((qlat, qlon), r[k], r[(k + 1) % n], kx);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, rec.muni));
                    }
                }
            }
        }
        let near = best.map_or(f64::INFINITY, |(d, _)| d);
        match (hit, best) {
            // 境界付近かどうかは、最寄りの辺が簡略化誤差の帯域内にあるかで決める
            (Some(m), _) => self.muni(m, near <= h.border_q as f64),
            (None, Some((d, m))) if d <= FALLBACK_Q => self.muni(m, true),
            _ => None,
        }
    }

    fn poly_rec(&self, pid: u32) -> Option<PolyRec> {
        if pid >= self.h.n_polys {
            return None;
        }
        let b = self.bytes();
        let o = self.h.pidx + pid as usize * POLY_REC;
        Some(PolyRec {
            muni: rd_u32(b, o)?,
            min_lat: rd_i32(b, o + 4)?,
            min_lon: rd_i32(b, o + 8)?,
            max_lat: rd_i32(b, o + 12)?,
            max_lon: rd_i32(b, o + 16)?,
            data: rd_u32(b, o + 20)?,
        })
    }

    fn rings(&self, rec: &PolyRec) -> Option<Vec<Ring>> {
        let mut c = Cur {
            b: self.bytes(),
            pos: self.h.pdata.checked_add(rec.data as usize)?,
        };
        let n_rings = c.varint()?;
        let mut out = Vec::new();
        for _ in 0..n_rings {
            let n = c.varint()?;
            let (mut lat, mut lon) = (0i32, 0i32);
            let mut ring = Vec::new();
            for _ in 0..n {
                lat = lat.wrapping_add(unzigzag(c.varint()?));
                lon = lon.wrapping_add(unzigzag(c.varint()?));
                ring.push((lat, lon));
            }
            out.push(ring);
        }
        Some(out)
    }

    fn string(&self, off: u32) -> Option<&str> {
        let b = self.bytes();
        let p = self.h.strings.checked_add(off as usize)?;
        let len = rd_u16(b, p)? as usize;
        std::str::from_utf8(b.get(p + 2..p + 2 + len)?).ok()
    }

    fn muni(&self, idx: u32, borderline: bool) -> Option<Muni<'_>> {
        if idx >= self.h.n_munis {
            return None;
        }
        let b = self.bytes();
        let o = self.h.munis + idx as usize * MUNI_REC;
        let code = if self.h.long_code {
            self.string(rd_u32(b, o)?)?
        } else {
            let raw = b.get(o..o + 8)?;
            let end = raw.iter().position(|&c| c == 0).unwrap_or(8);
            std::str::from_utf8(&raw[..end]).ok()?
        };
        Some(Muni {
            code,
            prefecture: self.string(rd_u32(b, o + 8)?)?,
            name: self.string(rd_u32(b, o + 12)?)?,
            borderline,
        })
    }
}
