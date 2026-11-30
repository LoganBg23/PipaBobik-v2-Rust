//! Сцени застосунку (/ui): файли вшиті в програму, стан — у data/ui.json.
//! Щодня при відкритті застосунку (не під час трансляції) — наступна сцена, по одній на день, до 28-ї.

use std::path::Path;

use serde_json::{json, Value};

pub const LAST: u32 = 28;
/// Пісня для першої сцени (грає в самому вікні застосунку, не через mpv — в OBS не потрапляє).
pub const SONG_ID: &str = "N1plSMkVWl8";

/// (шлях, тип, вміст)
pub const ASSETS: &[(&str, &str, &[u8])] = &[
    ("s.js", "text/javascript; charset=utf-8", include_bytes!("../../../web/ui/s.js")),
    ("m/7.webp", "image/webp", include_bytes!("../../../web/ui/m/7.webp")),
    ("m/13.webp", "image/webp", include_bytes!("../../../web/ui/m/13.webp")),
    ("m/19.mp4", "video/mp4", include_bytes!("../../../web/ui/m/19.mp4")),
    ("f/pd-cyr.woff2", "font/woff2", include_bytes!("../../../web/ui/f/pd-cyr.woff2")),
    ("f/pd-lat.woff2", "font/woff2", include_bytes!("../../../web/ui/f/pd-lat.woff2")),
    ("f/cv-cyr.woff2", "font/woff2", include_bytes!("../../../web/ui/f/cv-cyr.woff2")),
    ("f/cv-lat.woff2", "font/woff2", include_bytes!("../../../web/ui/f/cv-lat.woff2")),
    ("f/OFL-PlayfairDisplay.txt", "text/plain; charset=utf-8", include_bytes!("../../../web/ui/f/OFL-PlayfairDisplay.txt")),
    ("f/OFL-Caveat.txt", "text/plain; charset=utf-8", include_bytes!("../../../web/ui/f/OFL-Caveat.txt")),
];

pub fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    ASSETS.iter().find(|(p, ..)| *p == path).map(|(_, ct, data)| (*ct, *data))
}

pub fn today() -> String {
    chrono::Local::now().date_naive().format("%Y-%m-%d").to_string()
}

/// Окрема сцена, що буває лише 31 грудня (поза чергою 1–28).
pub const NYE: u32 = 31;

fn load(file: &Path) -> Value {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

/// Яку сцену показати сьогодні (None — сьогодні вже була або всі 28 позаду).
/// 31 грудня — своя сцена; черга того дня стоїть і продовжиться завтра.
pub fn pending(file: &Path, today: &str) -> Option<u32> {
    let v = load(file);
    if today.ends_with("-12-31") {
        return (v["nye"].as_str() != Some(today)).then_some(NYE);
    }
    let next = v["next"].as_u64().unwrap_or(1).max(1) as u32;
    (next <= LAST && v["day"].as_str() != Some(today)).then_some(next)
}

/// Сцену закрили кліком. Повертає, чи щось змінилось.
pub fn done(file: &Path, n: u32, today: &str) -> bool {
    if pending(file, today) != Some(n) {
        return false;
    }
    let mut v = load(file);
    if n == NYE {
        v["nye"] = json!(today);
    } else {
        v["next"] = json!(n + 1);
        v["day"] = json!(today);
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, v.to_string()).is_ok() && std::fs::rename(&tmp, file).is_ok()
}

/// Діапазон байтів із заголовка Range ("bytes=a-b", "bytes=a-", "bytes=-n").
pub fn range(h: &str, len: usize) -> Option<(usize, usize)> {
    let spec = h.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if len == 0 {
        return None;
    }
    let (start, end) = if a.is_empty() {
        let n: usize = b.parse().ok()?;
        (len.saturating_sub(n), len - 1)
    } else {
        let s: usize = a.parse().ok()?;
        let e = if b.is_empty() { len - 1 } else { b.parse::<usize>().ok()?.min(len - 1) };
        (s, e)
    };
    (start <= end && start < len).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_per_day_in_order_then_stops() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("ui.json");
        assert_eq!(pending(&f, "2026-12-01"), Some(1));
        // не закрили — того ж дня показується знову та сама
        assert_eq!(pending(&f, "2026-12-01"), Some(1));
        assert!(!done(&f, 2, "2026-12-01"));
        assert!(done(&f, 1, "2026-12-01"));
        assert_eq!(pending(&f, "2026-12-01"), None);
        assert!(!done(&f, 2, "2026-12-01"));
        // пропущені дні нічого не перескакують
        assert_eq!(pending(&f, "2026-12-05"), Some(2));
        for (i, n) in (2..=LAST).enumerate() {
            let d = format!("2027-01-{:02}", i + 1);
            assert_eq!(pending(&f, &d), Some(n));
            assert!(done(&f, n, &d));
        }
        assert_eq!(pending(&f, "2027-06-01"), None);
        assert_eq!(pending(&f, "2030-01-01"), None);
    }

    #[test]
    fn new_years_eve_is_separate() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("ui.json");
        assert!(done(&f, 1, "2026-12-30"));
        // 31 грудня — своя сцена, черга не рухається
        assert_eq!(pending(&f, "2026-12-31"), Some(NYE));
        assert!(!done(&f, 2, "2026-12-31"));
        assert!(done(&f, NYE, "2026-12-31"));
        assert_eq!(pending(&f, "2026-12-31"), None);
        assert_eq!(pending(&f, "2027-01-01"), Some(2));
        assert!(done(&f, 2, "2027-01-01"));
        // і наступного року знову
        assert_eq!(pending(&f, "2027-12-31"), Some(NYE));
        // навіть коли всі 28 позаду
        std::fs::write(&f, r#"{"next":29,"day":"2027-02-01"}"#).unwrap();
        assert_eq!(pending(&f, "2027-12-31"), Some(NYE));
        assert_eq!(pending(&f, "2028-01-01"), None);
    }

    #[test]
    fn all_assets_present() {
        for (p, _, data) in ASSETS {
            assert!(!data.is_empty(), "{p}");
        }
        assert!(asset("s.js").is_some());
        assert!(asset("../config.toml").is_none());
    }

    #[test]
    fn byte_ranges() {
        assert_eq!(range("bytes=0-", 10), Some((0, 9)));
        assert_eq!(range("bytes=2-4", 10), Some((2, 4)));
        assert_eq!(range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(range("bytes=5-100", 10), Some((5, 9)));
        assert_eq!(range("bytes=20-", 10), None);
        assert_eq!(range("items=0-1", 10), None);
    }
}
