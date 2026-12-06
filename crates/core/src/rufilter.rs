//! Фільтр російської музики.
//!
//! Три перевірки, від найдешевшої до найточнішої:
//!   1. мова назви: літери ы/э/ъ/ё або типово російські слова (без українських і/ї/є/ґ);
//!   2. вбудований список російських виконавців + ваш список із config.toml;
//!   3. країна виконавця з відкритої бази MusicBrainz (кешується в data/artist_country.json).
//!
//! Фільтр евристичний: щось може проскочити або рідко спрацювати зайве — тоді трек можна
//! «Розбанити» в застосунку, і фільтр більше його не чіпатиме.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::fsutil::{atomic_write, quarantine};
use crate::rulists::{RU_AREAS, RU_ARTISTS, RU_SHARED_WORDS, RU_WORDS};

const UA: &[char] = &['і', 'ї', 'є', 'ґ', 'І', 'Ї', 'Є', 'Ґ'];
const BY: &[char] = &['ў', 'Ў']; // білоруська теж має ы/э/ё — її не чіпаємо за мовою
/// Літери, яких немає в російській, але є в казахській, киргизькій, сербській і македонській (малі).
const OTHER_CYRILLIC: &[char] = &['ә', 'ғ', 'қ', 'ң', 'ө', 'ұ', 'ү', 'һ', 'ђ', 'ћ', 'ј', 'љ', 'њ', 'џ', 'ѓ', 'ќ', 'ѕ'];
/// Скільки пам'ятати «країну не знайдено» (у пам'яті, не на диску): потім запит повторюється.
const EMPTY_TTL: Duration = Duration::from_secs(6 * 3600);

static SPLIT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\s*(?:,|&|\+|;|\||/|×|\b(?:feat|ft|featuring|vs|with)\b\.?|\bx\b|(?:^|\s)х(?:\s|$)|(?:^|\s)и(?:\s|$)|\band\b)\s*").unwrap()
});
/// «feat. X» / «ft. X» / «featuring X» у назві треку (до закриваючої дужки).
static FEAT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\b(?:feat|ft|featuring)\b\.?\s*([^()\[\]]+)").unwrap());
static WORD: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)[а-яёіїєґ']+").unwrap());
static SPACES: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
/// Список виконавців у нормалізованому вигляді: запис на кшталт «t.a.t.u.» інакше ніколи б не збігся.
static ARTISTS: Lazy<HashSet<String>> = Lazy::new(|| RU_ARTISTS.iter().map(|a| norm(a)).collect());

pub fn norm(s: &str) -> String {
    let s = s.to_lowercase().replace('ё', "е");
    let s = SPACES.replace_all(s.trim(), " ").into_owned();
    let s = s.strip_suffix(" - topic").map(str::to_string).unwrap_or(s);
    s.trim_matches(|c| c == ' ' || c == '.').to_string()
}

pub fn split_artists(artist: &str) -> Vec<String> {
    let parts: Vec<String> = SPLIT.split(artist).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() && !artist.is_empty() {
        vec![artist.to_string()]
    } else {
        parts
    }
}

/// Співавтори, названі лише в назві треку: «Назва (feat. А & Б)».
pub fn title_featured(title: &str) -> Vec<String> {
    FEAT.captures_iter(title)
        .flat_map(|c| {
            let tail = c[1].split(" - ").next().unwrap_or("").to_string();
            split_artists(&tail)
        })
        .collect()
}

/// Російська мова за текстом. Ознаки зважуються, а не вистачає однієї сумнівної:
/// «ъ» є в кожному болгарському слові, «ы»/«э» — у казахській і киргизькій, а слова зі `RU_SHARED_WORDS` —
/// у сербській, болгарській і македонській. Українські/білоруські/казахські/сербські літери виключають російську.
pub fn russian_language(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let low = text.to_lowercase();
    if low.chars().any(|c| UA.contains(&c) || BY.contains(&c) || OTHER_CYRILLIC.contains(&c)) {
        return false;
    }
    let mut score = 0;
    for m in WORD.find_iter(&low) {
        let w = m.as_str();
        if RU_WORDS.contains(&w) {
            score += if RU_SHARED_WORDS.contains(&w) { 1 } else { 2 };
        } else if w.contains('ё') {
            score += 2;
        } else if w.contains(['ы', 'э']) {
            score += 1;
        }
    }
    if low.contains("люблю тебя") {
        score += 2;
    }
    score >= 2
}

/// Екранує спецсимволи Lucene у значенні всередині лапок: `\` і `"`.
fn lucene_escape(name: &str) -> String {
    name.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Скільки чекати за заголовком `Retry-After` (секунди); без нього — хвилину. Обмежено 5 с … 10 хв.
fn parse_retry_after(h: Option<&str>) -> Duration {
    let secs = h.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(60);
    Duration::from_secs(secs.clamp(5, 600))
}

/// Читає кеш країн; пошкоджений файл не губиться (копія `.bad`), порожні результати не переносяться.
fn load_cache(path: &Path) -> HashMap<String, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("Кеш країн {} не прочитано: {e}", path.display());
            }
            return HashMap::new();
        }
    };
    match serde_json::from_str::<HashMap<String, String>>(&text) {
        Ok(m) => m.into_iter().filter(|(_, v)| !v.is_empty()).collect(),
        Err(e) => {
            let kept = quarantine(path);
            tracing::warn!("Кеш країн {} пошкоджено ({e}){}", path.display(), if kept { " — копію збережено як .bad" } else { "" });
            HashMap::new()
        }
    }
}

pub struct RuFilter {
    cache_path: PathBuf,
    pub extra: std::sync::Mutex<HashSet<String>>,
    cache: std::sync::Mutex<HashMap<String, String>>,
    /// Виконавці, для яких MusicBrainz не дав країни: пам'ятаємо лише в пам'яті й недовго.
    empty: std::sync::Mutex<HashMap<String, Instant>>,
    http: reqwest::Client,
    lock: Mutex<Instant>,
    offline_until: std::sync::Mutex<Option<Instant>>,
}

/// Чому запит до MusicBrainz не дав відповіді.
enum Failure {
    /// Лише цей запит поганий (напр. HTTP 400): сервіс не вважаємо недоступним.
    Skip(String),
    /// Сервіс недоступний на вказаний час.
    Offline(Duration, String),
}

impl RuFilter {
    pub fn new(cache_path: PathBuf, extra: &[String], http: reqwest::Client) -> Self {
        let cache = load_cache(&cache_path);
        Self {
            cache_path,
            extra: std::sync::Mutex::new(extra.iter().map(|a| norm(a)).filter(|a| !a.is_empty()).collect()),
            cache: std::sync::Mutex::new(cache),
            empty: std::sync::Mutex::new(HashMap::new()),
            http,
            lock: Mutex::new(Instant::now() - Duration::from_secs(5)),
            offline_until: std::sync::Mutex::new(None),
        }
    }

    pub fn set_extra(&self, extra: &[String]) {
        *self.extra.lock().unwrap() = extra.iter().map(|a| norm(a)).filter(|a| !a.is_empty()).collect();
    }

    fn save(&self) {
        let data = serde_json::to_string(&*self.cache.lock().unwrap()).unwrap_or_default();
        if let Err(e) = atomic_write(&self.cache_path, data.as_bytes()) {
            tracing::warn!("Кеш країн не збережено: {e}");
        }
    }

    /// Перевірки без інтернету: мова і список виконавців (виконавець, його співавтори, співавтори з назви).
    pub fn quick_check(&self, title: &str, artist: &str, album: &str) -> Option<String> {
        if russian_language(&format!("{title} {album}")) || russian_language(artist) {
            return Some("російською мовою".into());
        }
        let extra = self.extra.lock().unwrap();
        // спершу повна назва («Король и Шут»), потім частини, потім співавтори з назви треку
        for name in std::iter::once(artist.to_string()).chain(split_artists(artist)).chain(title_featured(title)) {
            let n = norm(&name);
            if n.is_empty() {
                continue;
            }
            if ARTISTS.contains(n.as_str()) || extra.contains(&n) {
                return Some(format!("російський виконавець ({name})"));
            }
        }
        None
    }

    pub async fn check(&self, title: &str, artist: &str, album: &str) -> Option<String> {
        if let Some(r) = self.quick_check(title, artist, album) {
            return Some(r);
        }
        let ua_text = format!("{title}{artist}").chars().any(|c| UA.contains(&c));
        let names = split_artists(artist).into_iter().take(3).chain(title_featured(title).into_iter().take(2));
        for name in names {
            let country = self.country(&name).await;
            if country.as_deref() == Some("RU") || (country.as_deref() == Some("SU") && !ua_text) {
                return Some(format!("російський виконавець ({name})"));
            }
        }
        None
    }

    fn cached(&self, key: &str) -> Option<Option<String>> {
        if let Some(c) = self.cache.lock().unwrap().get(key) {
            return Some((!c.is_empty()).then(|| c.clone()));
        }
        let mut empty = self.empty.lock().unwrap();
        match empty.get(key) {
            Some(t) if t.elapsed() < EMPTY_TTL => Some(None),
            Some(_) => {
                empty.remove(key);
                None
            }
            None => None,
        }
    }

    async fn fetch(&self, name: &str) -> Result<Value, Failure> {
        let res = self
            .http
            .get("https://musicbrainz.org/ws/2/artist/")
            .query(&[("query", format!("artist:\"{}\"", lucene_escape(name))), ("fmt", "json".into()), ("limit", "5".into())])
            .header("User-Agent", "pipabobik/2.0 ( https://github.com/LoganBg23/PipaBobik-v2-Rust )")
            .timeout(Duration::from_secs(5))
            .send()
            .await;
        match res {
            Ok(r) if r.status().is_success() => r.json::<Value>().await.map_err(|e| Failure::Offline(Duration::from_secs(300), e.to_string())),
            Ok(r) => {
                let status = r.status();
                let msg = format!("HTTP {status}");
                match status.as_u16() {
                    // некоректний запит для цього імені — не привід вимикати перевірку для всіх
                    400 => Err(Failure::Skip(msg)),
                    429 | 503 => {
                        let retry = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).map(str::to_string);
                        Err(Failure::Offline(parse_retry_after(retry.as_deref()), msg))
                    }
                    _ => Err(Failure::Offline(Duration::from_secs(300), msg)),
                }
            }
            Err(e) => Err(Failure::Offline(Duration::from_secs(300), e.to_string())),
        }
    }

    pub async fn country(&self, name: &str) -> Option<String> {
        let key = norm(name);
        if key.is_empty() {
            return None;
        }
        if let Some(c) = self.cached(&key) {
            return c;
        }
        if matches!(*self.offline_until.lock().unwrap(), Some(t) if Instant::now() < t) {
            return None;
        }
        let data = {
            let mut last = self.lock.lock().await;
            if let Some(c) = self.cached(&key) {
                return c;
            }
            // MusicBrainz дозволяє 1 запит на секунду
            let wait = Duration::from_millis(1100).saturating_sub(last.elapsed());
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            *last = Instant::now();
            match self.fetch(name).await {
                Ok(v) => v,
                Err(Failure::Skip(e)) => {
                    tracing::info!("MusicBrainz не прийняв запит для «{name}» ({e}) — пропускаю цього виконавця");
                    return None;
                }
                Err(Failure::Offline(d, e)) => {
                    tracing::info!("MusicBrainz недоступний ({e}) — перевіряю лише за мовою і списком ще {} с", d.as_secs());
                    *self.offline_until.lock().unwrap() = Some(Instant::now() + d);
                    return None;
                }
            }
        };
        let country = pick_country(&key, data["artists"].as_array().map(|a| a.as_slice()).unwrap_or(&[]));
        match &country {
            Some(c) => {
                self.cache.lock().unwrap().insert(key, c.clone());
                self.save();
            }
            None => {
                self.empty.lock().unwrap().insert(key, Instant::now());
            }
        }
        country
    }
}

pub fn pick_country(key: &str, artists: &[Value]) -> Option<String> {
    for a in artists {
        let score = a["score"].as_i64().or_else(|| a["score"].as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
        if score < 90 {
            continue;
        }
        let mut names = vec![norm(a["name"].as_str().unwrap_or(""))];
        if let Some(al) = a["aliases"].as_array() {
            names.extend(al.iter().map(|x| norm(x["name"].as_str().unwrap_or(""))));
        }
        if !names.iter().any(|n| n == key) {
            continue;
        }
        let c = a["country"].as_str().unwrap_or("").to_uppercase();
        if !c.is_empty() {
            return Some(c);
        }
        for area_key in ["area", "begin-area"] {
            let area = norm(a[area_key]["name"].as_str().unwrap_or(""));
            if RU_AREAS.contains(&area.as_str()) {
                return Some("RU".into());
            }
            if area == "soviet union" {
                return Some("SU".into());
            }
        }
        // у цього однойменного виконавця країни немає — дивимось наступних кандидатів
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn f() -> RuFilter {
        let dir = std::env::temp_dir().join(format!("ruf-{}", rand::random::<u32>()));
        RuFilter::new(dir.join("c.json"), &["Мій Рос".into()], reqwest::Client::new())
    }

    #[test]
    fn language_and_artists() {
        assert!(russian_language("Ты моя любовь"));
        assert!(russian_language("я тебя люблю"));
        assert!(!russian_language("Обійми мене"));
        assert!(!russian_language("Shape of You"));
        let r = f();
        assert!(r.quick_check("Song", "Король и Шут", "").is_some());
        assert!(r.quick_check("Song", "Morgenshtern & Someone", "").is_some());
        assert!(r.quick_check("Song", "мій рос", "").is_some());
        assert!(r.quick_check("Обійми", "Океан Ельзи", "").is_none());
        assert_eq!(split_artists("A feat. B, C & D"), vec!["A", "B", "C", "D"]);
        assert_eq!(norm("Artist - Topic"), "artist");
    }

    #[test]
    fn musicbrainz_pick() {
        let a = vec![json!({"score": 100, "name": "X", "area": {"name": "Moscow"}})];
        assert_eq!(pick_country("x", &a).as_deref(), Some("RU"));
        let a = vec![json!({"score": 80, "name": "X", "country": "RU"})];
        assert_eq!(pick_country("x", &a), None);
        let a = vec![json!({"score": 100, "name": "Y", "aliases": [{"name": "X"}], "country": "ua"})];
        assert_eq!(pick_country("x", &a).as_deref(), Some("UA"));
    }

    #[test]
    fn splitting_and_title_features() {
        assert_eq!(split_artists("Artist featuring Other"), vec!["Artist", "Other"]);
        assert_eq!(split_artists("Feather Band"), vec!["Feather Band"]);
        assert_eq!(split_artists("Kizaru × Big Baby Tape"), vec!["Kizaru", "Big Baby Tape"]);
        assert_eq!(title_featured("Song (feat. A & B)"), vec!["A", "B"]);
        assert_eq!(title_featured("Song ft. X - Remix"), vec!["X"]);
        assert!(title_featured("Soft Left").is_empty());
    }

    #[test]
    fn language_is_not_guessed_from_one_shared_sign() {
        assert!(!russian_language("Българско момиче"));
        assert!(!russian_language("Она"));
        assert!(!russian_language("Қазақ әні"));
        assert!(russian_language("Она моя звезда"));
        assert!(russian_language("Всё хорошо"));
    }

    #[test]
    fn lucene_escape_and_retry_after() {
        assert_eq!(lucene_escape(r#"X "Y" \ Z"#), r#"X \"Y\" \\ Z"#);
        assert_eq!(parse_retry_after(Some("30")), Duration::from_secs(30));
        assert_eq!(parse_retry_after(Some("99999")), Duration::from_secs(600));
        assert_eq!(parse_retry_after(None), Duration::from_secs(60));
    }

    #[test]
    fn pick_country_skips_candidate_without_country() {
        let a = vec![json!({"score": 100, "name": "X"}), json!({"score": 95, "name": "X", "country": "ua"})];
        assert_eq!(pick_country("x", &a).as_deref(), Some("UA"));
    }

    #[test]
    fn broken_cache_is_quarantined_and_save_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("artist_country.json");
        std::fs::write(&p, "{broken").unwrap();
        let f = RuFilter::new(p.clone(), &[], reqwest::Client::new());
        assert_eq!(std::fs::read_to_string(dir.path().join("artist_country.json.bad")).unwrap(), "{broken");
        f.cache.lock().unwrap().insert("x".into(), "UA".into());
        f.save();
        let f2 = RuFilter::new(p, &[], reqwest::Client::new());
        assert_eq!(f2.cached("x"), Some(Some("UA".to_string())));
    }
}
