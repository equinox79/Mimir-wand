//! 複数の mgc.bin をまとめて引く。日本（国土数値情報）を優先し、海外の OSM パックを後ろに重ねる使い方を想定する。
//!
//! - 順番は階層（市区町村 → 州・県 → 国）、同じ階層の中では追加した順
//! - `lookup`: 順に引いて、最初に見つかった結果
//! - `lookup_near`: どのポリゴンの中でもない点は、階層ごとに最寄りを探し、`max_m` 以内の候補がある最初の階層で
//!   いちばん近いもの。州や国の粗いポリゴンが、簡略化の差でわずかに近いだけで市区町村に勝たないようにする

use crate::{Error, Geo, Muni};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Municipality,
    Admin1,
    Country,
}

impl Level {
    /// パックのファイル名（`asia-admin1.mgc.bin` など）から階層を決める。どれでもなければ市区町村
    pub fn from_file_name(name: &str) -> Level {
        let stem = name.strip_suffix(".mgc.bin").unwrap_or(name);
        if stem.ends_with("-admin1") {
            Level::Admin1
        } else if stem.ends_with("-country") {
            Level::Country
        } else {
            Level::Municipality
        }
    }
}

/// 検索結果。出典表示はパックごとに違うので、当たったパックのものを持つ
#[derive(Debug, Clone, PartialEq)]
pub struct SetHit<'a> {
    pub muni: Muni<'a>,
    pub attribution: &'a str,
    /// ポリゴンの中なら 0
    pub distance_m: f64,
}

#[derive(Default)]
pub struct GeoSet {
    layers: Vec<(Level, Geo)>, // 階層の順
}

impl GeoSet {
    pub fn new() -> GeoSet {
        GeoSet::default()
    }

    /// 同じ階層の中では、先に追加したものが優先
    pub fn add(&mut self, level: Level, geo: Geo) {
        let at = self.layers.partition_point(|(l, _)| *l <= level);
        self.layers.insert(at, (level, geo));
    }

    /// `primary`（市区町村）を最優先にして、`packs_dir` の `*.mgc.bin` をファイル名の順に重ねる
    pub fn open(primary: impl AsRef<Path>, packs_dir: Option<&Path>) -> Result<GeoSet, Error> {
        let mut set = GeoSet::new();
        set.add(Level::Municipality, Geo::open(primary)?);
        let Some(dir) = packs_dir else { return Ok(set) };
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .map(|e| e.map(|e| e.path()))
            .collect::<Result<_, _>>()?;
        files.sort();
        for path in files {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.ends_with(".mgc.bin") {
                set.add(Level::from_file_name(name), Geo::open(&path)?);
            }
        }
        Ok(set)
    }

    pub fn len(&self) -> usize {
        self.layers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// 収録しているすべての出典表示（重複なし、引く順）
    pub fn attributions(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for (_, g) in &self.layers {
            if !out.contains(&g.attribution()) {
                out.push(g.attribution());
            }
        }
        out
    }

    /// 座標 → 市区町村。どのパックにも無ければ None
    pub fn lookup(&self, lat: f64, lon: f64) -> Option<SetHit<'_>> {
        self.layers.iter().find_map(|(_, g)| {
            Some(SetHit {
                muni: g.lookup(lat, lon)?,
                attribution: g.attribution(),
                distance_m: 0.0,
            })
        })
    }

    /// `lookup` で見つからない点は、`max_m` メートル以内の最寄りを「付近」で返す
    pub fn lookup_near(&self, lat: f64, lon: f64, max_m: f64) -> Option<SetHit<'_>> {
        if let Some(hit) = self.lookup(lat, lon) {
            return Some(hit);
        }
        self.layers.chunk_by(|a, b| a.0 == b.0).find_map(|group| {
            let mut best: Option<SetHit<'_>> = None;
            for (_, g) in group {
                let Some(n) = g.lookup_near(lat, lon, max_m) else {
                    continue;
                };
                if best.as_ref().is_none_or(|b| n.distance_m < b.distance_m) {
                    best = Some(SetHit {
                        muni: n.muni,
                        attribution: g.attribution(),
                        distance_m: n.distance_m,
                    });
                }
            }
            best
        })
    }
}
