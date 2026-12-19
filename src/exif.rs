//! 画像の EXIF から撮影日と撮影地を読む。撮影地は手元のデータで市区町村にする（通信しない）

use std::sync::LazyLock;

/// 日本以外（アジア・ロシア極東・オセアニア）の地域パック。OpenStreetMap（ODbL）由来
const PACKS: &[(&str, &[u8])] = &[
    ("asia-admin1.mgc.bin", include_bytes!("../assets/osm/asia-admin1.mgc.bin")),
    ("asia-central.mgc.bin", include_bytes!("../assets/osm/asia-central.mgc.bin")),
    ("asia-country.mgc.bin", include_bytes!("../assets/osm/asia-country.mgc.bin")),
    ("asia-east.mgc.bin", include_bytes!("../assets/osm/asia-east.mgc.bin")),
    ("asia-se.mgc.bin", include_bytes!("../assets/osm/asia-se.mgc.bin")),
    ("asia-south.mgc.bin", include_bytes!("../assets/osm/asia-south.mgc.bin")),
    ("asia-west.mgc.bin", include_bytes!("../assets/osm/asia-west.mgc.bin")),
    ("oceania-admin1.mgc.bin", include_bytes!("../assets/osm/oceania-admin1.mgc.bin")),
    ("oceania-au-nz.mgc.bin", include_bytes!("../assets/osm/oceania-au-nz.mgc.bin")),
    ("oceania-country.mgc.bin", include_bytes!("../assets/osm/oceania-country.mgc.bin")),
    ("oceania-islands.mgc.bin", include_bytes!("../assets/osm/oceania-islands.mgc.bin")),
    ("ru-fe.mgc.bin", include_bytes!("../assets/osm/ru-fe.mgc.bin")),
];

/// 日本（国土数値情報）を最優先にして、海外のパックを重ねる
static GEO: LazyLock<mgc::GeoSet> = LazyLock::new(|| {
    let mut set = mgc::GeoSet::new();
    let japan = ("japan.mgc.bin", include_bytes!("../assets/mgc.bin").as_slice());
    for (name, bytes) in std::iter::once(&japan).chain(PACKS) {
        if let Ok(geo) = mgc::Geo::from_bytes(bytes.to_vec()) {
            set.add(mgc::Level::from_file_name(name), geo);
        }
    }
    set
});

/// 地名データの出典（画面に出すことが利用条件）
pub fn attribution() -> String {
    GEO.attributions().join(" / ")
}

/// 撮影地
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// ファイル名に使う地名（日本は市区町村、海外は州・都市などの大きい区分）
    pub name: String,
    /// 画面に出す名前（上の区分つき。境界や水上は「付近」）
    pub label: String,
}

#[derive(Debug, Default)]
pub struct Exif {
    /// YYYYMMDD
    pub date: Option<String>,
    pub place: Option<Place>,
}

/// JPEG・PNG（eXIf）・WebP に対応する
pub fn read(data: &[u8]) -> Exif {
    let Some(tiff) = tiff_of(data) else { return Exif::default() };
    Exif { date: tiff.taken(), place: tiff.position().and_then(|(lat, lon)| place(lat, lon)) }
}

fn place(lat: f64, lon: f64) -> Option<Place> {
    let m = GEO.lookup_near(lat, lon, 30_000.0)?.muni;
    let suffix = if m.borderline { "付近" } else { "" };
    // 海外の code は「国:番号」。細かい区分は現地語で分かりにくいので、名前には大きい区分を使う
    let abroad = m.code.contains(':');
    let name = if abroad && !m.prefecture.is_empty() { m.prefecture } else { m.name };
    let space = if abroad && !m.prefecture.is_empty() { " " } else { "" };
    Some(Place { name: name.to_string(), label: format!("{}{space}{}{suffix}", m.prefecture, m.name) })
}

fn tiff_of(data: &[u8]) -> Option<Tiff<'_>> {
    let tiff = if data.starts_with(&[0xFF, 0xD8]) {
        after(data, b"Exif\0\0")?
    } else if data.starts_with(b"\x89PNG") {
        after(data, b"eXIf")?
    } else if data.starts_with(b"RIFF") {
        let chunk = after(data, b"EXIF")?.get(4..)?; // 長さの4バイトを飛ばす
        chunk.strip_prefix(b"Exif\0\0").unwrap_or(chunk)
    } else {
        return None;
    };
    Tiff::new(tiff)
}

fn after<'a>(data: &'a [u8], marker: &[u8]) -> Option<&'a [u8]> {
    let at = data.windows(marker.len()).position(|w| w == marker)?;
    data.get(at + marker.len()..)
}

struct Tiff<'a> {
    data: &'a [u8],
    little: bool,
}

impl<'a> Tiff<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let little = match data.get(..4)? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        Some(Self { data, little })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    /// ディレクトリから tag の項目の位置を探す
    fn find(&self, ifd: usize, tag: u16) -> Option<usize> {
        let count = self.u16(ifd)? as usize;
        (0..count).map(|i| ifd + 2 + i * 12).find(|&e| self.u16(e) == Some(tag))
    }

    /// 緯度・経度（十進の度。南と西は負）
    fn position(&self) -> Option<(f64, f64)> {
        let ifd0 = self.u32(4)? as usize;
        let gps = self.u32(self.find(ifd0, 0x8825)? + 8)? as usize;
        // 度・分・秒の3つの分数
        let degrees = |tag: u16| -> Option<f64> {
            let at = self.u32(self.find(gps, tag)? + 8)? as usize;
            let mut total = 0.0;
            for (i, unit) in [1.0, 60.0, 3600.0].into_iter().enumerate() {
                let den = self.u32(at.checked_add(i * 8 + 4)?)?;
                if den == 0 {
                    return None;
                }
                total += self.u32(at + i * 8)? as f64 / den as f64 / unit;
            }
            Some(total)
        };
        let negative = |tag: u16, ch: u8| self.find(gps, tag).and_then(|e| self.data.get(e + 8)) == Some(&ch);
        let lat = degrees(2)? * if negative(1, b'S') { -1.0 } else { 1.0 };
        let lon = degrees(4)? * if negative(3, b'W') { -1.0 } else { 1.0 };
        Some((lat, lon))
    }

    fn taken(&self) -> Option<String> {
        let ifd0 = self.u32(4)? as usize;
        let exif = self.u32(self.find(ifd0, 0x8769)? + 8)? as usize;
        // 撮影日時。なければデジタル化した日時
        let entry = self.find(exif, 0x9003).or_else(|| self.find(exif, 0x9004))?;
        let at = self.u32(entry + 8)? as usize;
        // "YYYY:MM:DD HH:MM:SS" の日付の部分
        let text = std::str::from_utf8(self.data.get(at..at.checked_add(10)?)?).ok()?;
        let date = crate::naming::normalize_date(text);
        (date.len() == 8 && !date.starts_with("0000")).then_some(date)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 撮影日時だけを持つ最小の EXIF 付き JPEG の先頭
    pub fn jpeg_with_date(date: &str) -> Vec<u8> {
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        // IFD0: ExifIFD への参照1件（位置 26）
        t.extend([1, 0, 0x69, 0x87, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
        // ExifIFD: DateTimeOriginal 1件（文字列は位置 44）
        t.extend([1, 0, 0x03, 0x90, 2, 0, 20, 0, 0, 0, 44, 0, 0, 0, 0, 0, 0, 0]);
        t.extend(date.as_bytes());
        t.push(0);
        [&[0xFF, 0xD8, 0xFF, 0xE1, 0, 80], &b"Exif\0\0"[..], &t].concat()
    }

    /// 緯度経度（度・分・秒）だけを持つ JPEG の先頭
    fn jpeg_with_position(lat: [u32; 3], lon: [u32; 3]) -> Vec<u8> {
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        // IFD0: GPS IFD への参照1件（位置 26）
        t.extend([1, 0, 0x25, 0x88, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
        // GPS IFD: 4件（分数は位置 80 と 104）
        t.extend([4, 0]);
        t.extend([1, 0, 2, 0, 2, 0, 0, 0, b'N', 0, 0, 0]);
        t.extend([2, 0, 5, 0, 3, 0, 0, 0, 80, 0, 0, 0]);
        t.extend([3, 0, 2, 0, 2, 0, 0, 0, b'E', 0, 0, 0]);
        t.extend([4, 0, 5, 0, 3, 0, 0, 0, 104, 0, 0, 0]);
        t.extend([0, 0, 0, 0]);
        for v in lat.into_iter().chain(lon) {
            t.extend(v.to_le_bytes());
            t.extend(1u32.to_le_bytes());
        }
        [&[0xFF, 0xD8, 0xFF, 0xE1, 0, 140], &b"Exif\0\0"[..], &t].concat()
    }

    #[test]
    fn finds_places_abroad() {
        // 公開された地点（ホーチミン市中心部・台北市・パリ）
        assert_eq!(place(10.7769, 106.7009).unwrap().name, "ホーチミン市");
        assert_eq!(place(25.03, 121.56).unwrap().name, "台北市");
        assert!(place(48.8566, 2.3522).is_none());
        assert!(attribution().contains("国土数値情報") && attribution().contains("OpenStreetMap"));
    }

    #[test]
    fn reads_capture_place() {
        // 東京タワー
        let jpeg = jpeg_with_position([35, 39, 31], [139, 44, 43]);
        let place = read(&jpeg).place.unwrap();
        assert_eq!((place.name.as_str(), place.label.starts_with("東京都港区")), ("港区", true));
        assert!(read(&jpeg_with_position([0, 0, 0], [0, 0, 0])).place.is_none());
        for n in 0..jpeg.len() {
            let _ = read(&jpeg[..n]);
        }
        assert!(!attribution().is_empty());
    }

    #[test]
    fn reads_capture_date() {
        let jpeg = jpeg_with_date("2026:11:05 09:30:00");
        assert_eq!(read(&jpeg).date.as_deref(), Some("20261105"));
        assert_eq!(read(&jpeg_with_date("0000:00:00 00:00:00")).date, None);
        // 壊れていても落ちない
        for n in 0..jpeg.len() {
            let _ = read(&jpeg[..n]);
        }
    }
}
