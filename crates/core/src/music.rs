//! YouTube Music: пошук (InnerTube — те саме API, що й сайт music.youtube.com),
//! отримання потоку й плейлистів через yt-dlp, лайки у вашому акаунті.
//!
//! yt-dlp — окрема програма (yt-dlp.exe). Якщо її немає в системі, бот сам завантажує її в bin/
//! і раз на тиждень оновлює: YouTube часто щось змінює, і свіжий yt-dlp — головна умова стабільності.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use tokio::sync::Semaphore;

use crate::fsutil::{atomic_write, quarantine};
use crate::paths;
use crate::proc::hidden;
use crate::track::{best_cover, now_secs, Track};

const ORIGIN: &str = "https://music.youtube.com";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// Версія клієнта WEB_REMIX за датою (так її будує ytmusicapi): зашита версія рано чи пізно застаріває.
fn client_version_on(date: chrono::NaiveDate) -> String {
    format!("1.{}.01.00", date.format("%Y%m%d"))
}

fn client_version() -> String {
    client_version_on(chrono::Utc::now().date_naive())
}
/// Кеш на диску (data/cache): пошук і фонові плейлисти живуть до 7 днів.
pub const CACHE_TTL: f64 = 7.0 * 86400.0;
/// Скільки треків фонового плейлиста тримати в кеші (і завантажувати за раз).
pub const PLAYLIST_LIMIT: usize = 100;
/// Кеш плейлиста старший за це — оновлюється у фоні, поки грає збережений.
const PLAYLIST_REFRESH: f64 = 6.0 * 3600.0;
const SEARCH_LIMIT: usize = 300;
const SEARCH_TTL: f64 = CACHE_TTL;
const COOKIES_TTL: Duration = Duration::from_secs(6 * 3600);
/// На скільки вхід Google вважається зламаним після справжньої помилки cookies (потім пробуємо знову).
const COOKIES_BROKEN_FOR: Duration = Duration::from_secs(20 * 60);
/// Після невдалого експорту cookies не повторюємо його так довго (з `force` — коротше).
const COOKIES_FAIL_BACKOFF: Duration = Duration::from_secs(10 * 60);
const COOKIES_FAIL_BACKOFF_FORCED: Duration = Duration::from_secs(60);
/// Раз на скільки (щонайбільше) пробуємо оновити yt-dlp, якщо оновлення не вдається.
const UPDATE_RETRY: Duration = Duration::from_secs(6 * 3600);
/// Термінове оновлення yt-dlp (коли треки поспіль не грають) — не частіше ніж раз на 30 хвилин.
const FORCE_UPDATE_RETRY: Duration = Duration::from_secs(30 * 60);
/// «Пісня» із запасного пошуку (yt-dlp) має бути такої тривалості: так відсіюються мікси, лайви й довгі збірки.
const FALLBACK_SONG_MIN: u64 = 30;
const FALLBACK_SONG_MAX: u64 = 20 * 60;
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const YTDLP_SUMS_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";
const DENO_ZIP: &str = "deno-x86_64-pc-windows-msvc.zip";
/// Фільтри пошуку YouTube Music («Пісні» / «Відео»), як у ytmusicapi.
const PARAMS_SONGS: &str = "EgWKAQIIAWoMEA4QChADEAQQCRAF";
const PARAMS_VIDEOS: &str = "EgWKAQIQAWoMEA4QChADEAQQCRAF";
/// Плейлисти YouTube Music: добірки самого YouTube Music, плейлисти людей, усі разом.
const PARAMS_PLAYLISTS: [&str; 3] = ["EgeKAQQoADgBagwQDhAKEAMQBRAJEAQ=", "EgeKAQQoAEABagwQDhAKEAMQBRAJEAQ=", "EgWKAQIoAWoMEA4QChADEAQQCRAF"];

static DURATION_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{1,2}(:\d{2}){1,2}$").unwrap());
static PLAYLIST_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[?&]list=([A-Za-z0-9_-]+)").unwrap());

#[derive(Debug)]
pub enum MusicError {
    LoginRequired,
    Other(String),
}

impl std::fmt::Display for MusicError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MusicError::LoginRequired => f.write_str("немає входу в Google"),
            MusicError::Other(s) => f.write_str(s),
        }
    }
}

pub fn parse_duration(s: &str) -> u64 {
    s.split(':').fold(0, |acc, p| acc * 60 + p.trim().parse::<u64>().unwrap_or(0))
}

fn runs_text(v: &Value) -> String {
    if let Some(s) = v["simpleText"].as_str() {
        return s.into();
    }
    v["runs"].as_array().map(|r| r.iter().filter_map(|x| x["text"].as_str()).collect()).unwrap_or_default()
}

fn page_type(run: &Value) -> &str {
    run["navigationEndpoint"]["browseEndpoint"]["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]["pageType"]
        .as_str()
        .unwrap_or("")
}

/// «Радіо» YouTube Music (відповідь `next` з плейлистом RDAMVM…) → схожі треки, по порядку близькості.
pub fn parse_radio(data: &Value) -> Vec<Track> {
    fn walk<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
        match v {
            Value::Object(m) => {
                if let Some(r) = m.get("playlistPanelVideoRenderer") {
                    out.push(r);
                }
                m.values().for_each(|x| walk(x, out));
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(data, &mut found);
    let mut seen = std::collections::HashSet::new();
    found
        .into_iter()
        .filter_map(|r| {
            let id = r["videoId"].as_str()?.to_string();
            if !seen.insert(id.clone()) {
                return None;
            }
            let title = runs_text(&r["title"]);
            // «Виконавець • Альбом • 2019» — беремо до першої крапки
            let byline = runs_text(&r["longBylineText"]);
            let byline = if byline.is_empty() { runs_text(&r["shortBylineText"]) } else { byline };
            let artist = byline.split(" • ").next().unwrap_or("").trim().to_string();
            let duration = parse_duration(&runs_text(&r["lengthText"]));
            let cover = best_cover(r["thumbnail"].get("thumbnails"), &id);
            (!title.is_empty()).then(|| Track { video_id: id, title, artist, duration, cover, ..Default::default() })
        })
        .collect()
}

/// Знайдений плейлист (для теми фонової музики).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FoundPlaylist {
    pub id: String,
    pub title: String,
    /// «YouTube Music • 50 songs» тощо — як показує YouTube Music.
    pub info: String,
}

fn find_playlist_id(v: &Value) -> Option<String> {
    match v {
        Value::Object(m) => {
            if let Some(id) = m.get("playlistId").and_then(Value::as_str) {
                return Some(id.to_string());
            }
            if let Some(b) = m.get("browseId").and_then(Value::as_str) {
                if let Some(id) = b.strip_prefix("VL") {
                    return Some(id.to_string());
                }
            }
            m.values().find_map(find_playlist_id)
        }
        Value::Array(a) => a.iter().find_map(find_playlist_id),
        _ => None,
    }
}

/// Результати пошуку плейлистів YouTube Music → список плейлистів.
pub fn parse_playlists(data: &Value, limit: usize) -> Vec<FoundPlaylist> {
    let mut items = Vec::new();
    collect_items(data, &mut items);
    let mut seen = std::collections::HashSet::new();
    items
        .into_iter()
        .filter_map(|it| {
            // пісні мають videoId — це не плейлист
            if it["playlistItemData"]["videoId"].is_string() {
                return None;
            }
            let id = it["navigationEndpoint"]["browseEndpoint"]["browseId"]
                .as_str()
                .and_then(|b| b.strip_prefix("VL"))
                .map(String::from)
                .or_else(|| find_playlist_id(&it["overlay"]))
                .or_else(|| find_playlist_id(it))?;
            let cols = it["flexColumns"].as_array()?;
            let col = |i: usize| cols.get(i).map(|c| runs_text(&c["musicResponsiveListItemFlexColumnRenderer"]["text"])).unwrap_or_default();
            let title = col(0);
            let info = col(1).trim_start_matches("Playlist • ").trim_start_matches("Плейлист • ").to_string();
            (!title.is_empty() && seen.insert(id.clone())).then_some(FoundPlaylist { id, title, info })
        })
        .take(limit)
        .collect()
}

/// Рядок результату пошуку YouTube Music → трек.
pub fn parse_item(it: &Value) -> Option<Track> {
    let vid = it["playlistItemData"]["videoId"]
        .as_str()
        .or_else(|| it["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"]["videoId"].as_str())
        .or_else(|| it["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"][0]["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str())?;
    let cols = it["flexColumns"].as_array()?;
    let col = |i: usize| &cols.get(i).unwrap_or(&Value::Null)["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let title = runs_text(col(0));
    let runs: Vec<Value> = col(1)["runs"].as_array().cloned().unwrap_or_default();
    // групи між « • »: [тип?] [виконавці] [альбом / перегляди] [тривалість]
    let mut groups: Vec<Vec<&Value>> = vec![vec![]];
    for r in &runs {
        if r["text"].as_str().map(|t| t.trim() == "•").unwrap_or(false) {
            groups.push(vec![]);
        } else {
            groups.last_mut().unwrap().push(r);
        }
    }
    let gtext = |g: &Vec<&Value>| g.iter().filter_map(|r| r["text"].as_str()).collect::<String>().trim().to_string();
    let mut artists: Vec<String> = runs
        .iter()
        .filter(|r| matches!(page_type(r), "MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL"))
        .filter_map(|r| r["text"].as_str().map(String::from))
        .collect();
    let album = runs.iter().find(|r| page_type(r) == "MUSIC_PAGE_TYPE_ALBUM").and_then(|r| r["text"].as_str()).unwrap_or("").to_string();
    let mut duration = groups.iter().rev().map(gtext).find(|t| DURATION_RE.is_match(t)).map(|t| parse_duration(&t)).unwrap_or(0);
    if duration == 0 {
        if let Some(fixed) = it["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"].as_object() {
            let t = runs_text(&Value::Object(fixed.clone()));
            if DURATION_RE.is_match(t.trim()) {
                duration = parse_duration(t.trim());
            }
        }
    }
    if artists.is_empty() {
        // без посилань: «Song • Виконавець • …» або «Виконавець • …»
        let kinds = ["Song", "Video", "Пісня", "Відео", "Episode"];
        let g = groups.iter().map(gtext).find(|t| !t.is_empty() && !kinds.contains(&t.as_str()) && !DURATION_RE.is_match(t));
        if let Some(g) = g {
            artists = vec![g];
        }
    }
    let explicit = it["badges"].as_array().map(|b| b.iter().any(|x| x["musicInlineBadgeRenderer"]["icon"]["iconType"] == "MUSIC_EXPLICIT_BADGE")).unwrap_or(false);
    let thumbs = &it["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"];
    Some(Track {
        video_id: vid.into(),
        title: if title.is_empty() { "Без назви".into() } else { title },
        artist: artists.join(", "),
        album,
        duration,
        cover: best_cover(Some(thumbs), vid),
        explicit,
        ..Default::default()
    })
}

fn collect_items<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            if let Some(it) = m.get("musicResponsiveListItemRenderer") {
                out.push(it);
                return;
            }
            // «Найкращий результат» (картка зверху) пропускаємо: там часто виконавець, а не пісня
            for (k, x) in m {
                if k != "musicCardShelfRenderer" {
                    collect_items(x, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| collect_items(x, out)),
        _ => {}
    }
}

pub fn parse_search(data: &Value, limit: usize) -> Vec<Track> {
    let mut items = Vec::new();
    collect_items(data, &mut items);
    let mut seen = std::collections::HashSet::new();
    items.into_iter().filter_map(parse_item).filter(|t| seen.insert(t.video_id.clone())).take(limit).collect()
}

/// Підпис для запитів від вашого імені (як це робить сайт music.youtube.com).
pub fn sapisid_hash(sapisid: &str, ts: u64) -> String {
    let mut h = Sha1::new();
    h.update(format!("{ts} {sapisid} {ORIGIN}"));
    format!("SAPISIDHASH {ts}_{}", hex::encode(h.finalize()))
}

/// Cookies YouTube з файлу Netscape (cookies.txt).
pub fn read_cookies(path: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else { return out };
    for line in text.lines() {
        let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() >= 7 && f[0].ends_with("youtube.com") && !f[6].is_empty() {
            out.insert(f[5].to_string(), f[6].trim_end().to_string());
        }
    }
    out
}

/// Шукає програму в PATH, не беручи скрипти `.cmd`/`.bat`: для них `cmd.exe` розбирав би `%`
/// в аргументах (на кшталт `%(.{url,…})j`), а потрібен лише справжній exe.
fn which_exe(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) { &[".exe", ""] } else { &[""] };
    for dir in std::env::split_paths(&path) {
        for ext in exts {
            let p = dir.join(format!("{name}{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Де взяти yt-dlp: поруч із ботом (bin/), у PATH або там, куди ставить winget.
pub fn find_ytdlp() -> Option<PathBuf> {
    let name = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
    let local = paths::bin_dir().join(name);
    if local.is_file() {
        return Some(local);
    }
    if let Some(p) = which_exe("yt-dlp") {
        return Some(p);
    }
    #[cfg(windows)]
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        let p = Path::new(&la).join("Microsoft").join("WinGet").join("Links").join("yt-dlp.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn find_deno() -> Option<PathBuf> {
    let own = paths::bin_dir().join(if cfg!(windows) { "deno.exe" } else { "deno" });
    if own.is_file() {
        return Some(own);
    }
    if let Some(p) = which_exe("deno") {
        return Some(p);
    }
    #[cfg(windows)]
    for env in ["LOCALAPPDATA", "USERPROFILE"] {
        if let Ok(base) = std::env::var(env) {
            for rel in [["Microsoft", "WinGet", "Links", "deno.exe"].as_slice(), [".deno", "bin", "deno.exe"].as_slice()] {
                let p = rel.iter().fold(PathBuf::from(&base), |p, x| p.join(x));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

pub struct MusicSource {
    pub cookies_from_browser: Mutex<String>,
    pub cookies_file: Mutex<String>,
    http: reqwest::Client,
    ytdlp: Mutex<Option<PathBuf>>,
    /// Вхід Google вважається зламаним до цього моменту (потім пробуємо знову).
    cookies_broken_until: Mutex<Option<Instant>>,
    cookies_at: Mutex<Option<Instant>>,
    /// Коли востаннє не вдався експорт cookies: не повторюємо його щоразу.
    cookies_fail_at: Mutex<Option<Instant>>,
    /// Одне завантаження yt-dlp / Deno за раз.
    ensure_lock: tokio::sync::Mutex<()>,
    /// Коли востаннє пробували оновити yt-dlp.
    update_try: Mutex<Option<Instant>>,
    /// Остання спроба термінового оновлення yt-dlp.
    force_try: Mutex<Option<Instant>>,
    export_lock: tokio::sync::Mutex<()>,
    slots: Semaphore,
    tmp_seq: AtomicU64,
    search_cache: Mutex<HashMap<(String, bool), (f64, Vec<Track>)>>,
    pub cache_dir: PathBuf,
    me: std::sync::OnceLock<std::sync::Weak<MusicSource>>,
    refreshing: Mutex<std::collections::HashSet<String>>,
    /// Deno: yt-dlp без нього не розв'язує захист YouTube, і посилання на звук відповідають 403.
    deno: Mutex<Option<PathBuf>>,
    /// До цього часу звук береться запасним способом (без входу Google, клієнт без JS):
    /// звичайні посилання щойно не відтворились.
    alt_until: Mutex<f64>,
}

/// Запасний спосіб отримати звук: без cookies, клієнт android_vr не потребує ні JS, ні PO-токена.
const ALT_EXTRACTOR_ARGS: &str = "youtube:player_client=android_vr,default;skip=hls,dash,translated_subs";
const ALT_FOR: f64 = 3600.0;

/// Збережений плейлист: коли збережено і треки (не більше PLAYLIST_LIMIT).
#[derive(serde::Serialize, serde::Deserialize)]
struct CachedPlaylist {
    saved_at: f64,
    tracks: Vec<Track>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedSearch {
    q: String,
    songs: bool,
    at: f64,
    tracks: Vec<Track>,
}

fn playlist_file(dir: &Path, pid: &str) -> PathBuf {
    let safe: String = pid.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    dir.join("playlists").join(format!("{safe}.json"))
}

/// Плейлист із кешу, якщо йому менше 7 днів: (коли збережено, треки).
pub fn load_cached_playlist(dir: &Path, pid: &str) -> Option<(f64, Vec<Track>)> {
    let c: CachedPlaylist = serde_json::from_str(&std::fs::read_to_string(playlist_file(dir, pid)).ok()?).ok()?;
    (now_secs() - c.saved_at < CACHE_TTL && !c.tracks.is_empty()).then_some((c.saved_at, c.tracks))
}

pub fn save_cached_playlist(dir: &Path, pid: &str, tracks: &[Track]) {
    let path = playlist_file(dir, pid);
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let c = CachedPlaylist { saved_at: now_secs(), tracks: tracks.iter().take(PLAYLIST_LIMIT).cloned().collect() };
    if let Err(e) = atomic_write(&path, serde_json::to_string(&c).unwrap_or_default().as_bytes()) {
        tracing::warn!("Кеш плейлиста {pid} не збережено: {e}");
    }
}

/// Запис кешу пошуку на диск: один запис за раз, унікальний тимчасовий файл.
fn write_search_cache(dir: &Path, items: &[CachedSearch]) {
    static WRITE: Mutex<()> = Mutex::new(());
    let _g = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let data = serde_json::to_string(items).unwrap_or_default();
    if let Err(e) = atomic_write(&dir.join("search.json"), data.as_bytes()) {
        tracing::warn!("Кеш пошуку не збережено: {e}");
    }
}

/// Тимчасовий файл, який зникає разом зі змінною (і при обриві запиту, і при таймауті).
struct TmpFile(PathBuf);

impl Drop for TmpFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Прибирає копії cookies `data/tmp/ck-*.txt`, що лишилися від попередніх запусків (обрив, вимкнення).
pub fn cleanup_tmp_cookies() {
    let mine = format!("ck-{}-", std::process::id());
    let Ok(rd) = std::fs::read_dir(paths::data_dir().join("tmp")) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("ck-") && name.ends_with(".txt") && !name.starts_with(&mine) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Запускає команду й чекає її завершення. `Ok(None)` — вичерпано час: тоді вбивається все дерево процесів
/// (yt-dlp.exe — лише завантажувач, справжня робота йде в дочірньому процесі).
async fn run_output(mut cmd: tokio::process::Command, timeout: Duration) -> std::io::Result<Option<std::process::Output>> {
    use std::process::Stdio;
    use tokio::io::AsyncReadExt;
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let pid = child.id();
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let read_out = tokio::spawn(async move {
        let mut b = Vec::new();
        if let Some(o) = out.as_mut() {
            let _ = o.read_to_end(&mut b).await;
        }
        b
    });
    let read_err = tokio::spawn(async move {
        let mut b = Vec::new();
        if let Some(o) = err.as_mut() {
            let _ = o.read_to_end(&mut b).await;
        }
        b
    });
    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => {
            let stdout = read_out.await.unwrap_or_default();
            let stderr = read_err.await.unwrap_or_default();
            Ok(Some(std::process::Output { status, stdout, stderr }))
        }
        Ok(Err(e)) => Err(e),
        Err(_) => {
            kill_tree(pid).await;
            let _ = child.kill().await;
            read_out.abort();
            read_err.abort();
            Ok(None)
        }
    }
}

/// Вбиває процес разом із дочірніми (Windows: taskkill /T). На інших системах нічого, лишається `kill`.
async fn kill_tree(pid: Option<u32>) {
    #[cfg(windows)]
    if let Some(pid) = pid {
        let mut c = hidden("taskkill");
        c.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let _ = tokio::time::timeout(Duration::from_secs(5), c.status()).await;
    }
    #[cfg(not(windows))]
    let _ = pid;
}

/// Прибирає з кешу все, що старше 7 днів.
pub fn prune_cache(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir.join("playlists")) else { return };
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|a| a.as_secs_f64() > CACHE_TTL).unwrap_or(false);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

impl MusicSource {
    pub fn new(cookies_from_browser: &str, cookies_file: &str, http: reqwest::Client) -> Self {
        Self {
            cookies_from_browser: Mutex::new(cookies_from_browser.trim().to_lowercase()),
            cookies_file: Mutex::new(cookies_file.trim().to_string()),
            http,
            ytdlp: Mutex::new(find_ytdlp()),
            cookies_broken_until: Mutex::new(None),
            cookies_at: Mutex::new(None),
            cookies_fail_at: Mutex::new(None),
            ensure_lock: tokio::sync::Mutex::new(()),
            update_try: Mutex::new(None),
            force_try: Mutex::new(None),
            export_lock: tokio::sync::Mutex::new(()),
            slots: Semaphore::new(2),
            tmp_seq: AtomicU64::new(0),
            search_cache: Mutex::new(HashMap::new()),
            cache_dir: paths::data_dir().join("cache"),
            me: std::sync::OnceLock::new(),
            refreshing: Mutex::new(Default::default()),
            deno: Mutex::new(find_deno()),
            alt_until: Mutex::new(0.0),
        }
    }

    /// Посилання на себе: щоб оновлювати кеш плейлиста у фоні.
    pub fn set_self(self: &std::sync::Arc<Self>) {
        let _ = self.me.set(std::sync::Arc::downgrade(self));
    }

    /// Завантажує збережені пошуки (до 7 днів), щоб повторні замовлення знаходились миттєво.
    pub fn load_search_cache(&self) {
        prune_cache(&self.cache_dir);
        let path = self.cache_dir.join("search.json");
        let Ok(text) = std::fs::read_to_string(&path) else { return };
        let items: Vec<CachedSearch> = match serde_json::from_str(&text) {
            Ok(i) => i,
            Err(e) => {
                let kept = quarantine(&path);
                tracing::warn!("Кеш пошуку пошкоджено ({e}){} — починаю з порожнього", if kept { ", копію збережено як .bad" } else { "" });
                return;
            }
        };
        let mut c = self.search_cache.lock().unwrap();
        for it in items.into_iter().filter(|i| now_secs() - i.at < SEARCH_TTL) {
            c.insert((it.q, it.songs), (it.at, it.tracks));
        }
    }

    fn search_cache_snapshot(&self) -> Vec<CachedSearch> {
        let c = self.search_cache.lock().unwrap();
        let mut v: Vec<CachedSearch> = c.iter().map(|((q, songs), (at, tracks))| CachedSearch { q: q.clone(), songs: *songs, at: *at, tracks: tracks.clone() }).collect();
        v.sort_by(|a, b| b.at.total_cmp(&a.at));
        v.truncate(SEARCH_LIMIT);
        v
    }

    #[cfg(test)]
    fn save_search_cache(&self) {
        write_search_cache(&self.cache_dir, &self.search_cache_snapshot());
    }

    pub fn ytdlp_path(&self) -> Option<PathBuf> {
        self.ytdlp.lock().unwrap().clone()
    }

    fn exported_cookies() -> PathBuf {
        paths::data_dir().join("yt-cookies.txt")
    }

    /// Вхід Google тимчасово вимкнено після справжньої помилки cookies (самі скидаються через 20 хв).
    fn cookies_broken(&self) -> bool {
        let mut g = self.cookies_broken_until.lock().unwrap();
        match *g {
            Some(t) if Instant::now() < t => true,
            Some(_) => {
                *g = None;
                false
            }
            None => false,
        }
    }

    fn mark_cookies_broken(&self) {
        *self.cookies_broken_until.lock().unwrap() = Some(Instant::now() + COOKIES_BROKEN_FOR);
    }

    fn uses_login(&self) -> bool {
        !self.cookies_broken()
            && (!self.cookies_from_browser.lock().unwrap().is_empty() || !self.cookies_file.lock().unwrap().is_empty())
    }

    /// Файл cookies, з яким працюють yt-dlp і лайки (None — без логіну).
    fn cookie_source(&self) -> Option<PathBuf> {
        if self.cookies_broken() {
            return None;
        }
        let file = self.cookies_file.lock().unwrap().clone();
        if !file.is_empty() && Path::new(&file).is_file() {
            return Some(PathBuf::from(file));
        }
        if self.cookies_from_browser.lock().unwrap().is_empty() {
            return None;
        }
        let p = Self::exported_cookies();
        p.is_file().then_some(p)
    }

    /// Раз на 6 годин переносить вхід Google з браузера у data/yt-cookies.txt.
    /// Так yt-dlp не розшифровує cookies Firefox на кожен трек — це найдовша частина запуску.
    pub async fn refresh_cookies(&self, force: bool) {
        let browser = self.cookies_from_browser.lock().unwrap().clone();
        if browser.is_empty() || self.cookies_broken() || !self.cookies_file.lock().unwrap().is_empty() {
            return;
        }
        let _g = self.export_lock.lock().await;
        let fresh = self.cookies_at.lock().unwrap().map(|t| t.elapsed() < COOKIES_TTL).unwrap_or(false);
        if fresh && !force && Self::exported_cookies().is_file() {
            return;
        }
        // після невдалого експорту не запускаємо його знову на кожен виклик
        let backoff = if force { COOKIES_FAIL_BACKOFF_FORCED } else { COOKIES_FAIL_BACKOFF };
        if self.cookies_fail_at.lock().unwrap().map(|t| t.elapsed() < backoff).unwrap_or(false) {
            return;
        }
        let Some(exe) = self.ensure_ytdlp().await else { return };
        let out = Self::exported_cookies();
        let _ = std::fs::create_dir_all(paths::data_dir());
        let tmp = out.with_extension("new");
        let _ = std::fs::remove_file(&tmp);
        let mut cmd = hidden(&exe);
        cmd.args(["--ignore-config", "--no-warnings", "--skip-download", "--flat-playlist", "--playlist-end", "1", "-q"])
            .arg("--cookies-from-browser")
            .arg(&browser)
            .arg("--cookies")
            .arg(&tmp)
            .arg("https://music.youtube.com/playlist?list=LM");
        let err = match run_output(cmd, Duration::from_secs(90)).await {
            Ok(Some(o)) => String::from_utf8_lossy(&o.stderr).to_string(),
            Ok(None) => "yt-dlp не відповів за 90 с".into(),
            Err(e) => e.to_string(),
        };
        if tmp.is_file() && std::fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false) {
            let _ = std::fs::rename(&tmp, &out);
            *self.cookies_at.lock().unwrap() = Some(Instant::now());
            *self.cookies_fail_at.lock().unwrap() = None;
            return;
        }
        let _ = std::fs::remove_file(&tmp);
        *self.cookies_fail_at.lock().unwrap() = Some(Instant::now());
        let low = err.to_lowercase();
        if low.contains("cookie") || low.contains(&browser) || low.contains("profile") {
            // логін недоступний (браузер не встановлено / профіль заблоковано) — граємо без нього
            tracing::warn!("Логін Google недоступний ({}) — працюю без нього", first_line(&err));
            self.mark_cookies_broken();
        } else {
            tracing::info!("Не вдалося перенести вхід Google: {}", first_line(&err));
        }
    }

    /// Чи є вхід Google (None — логін не налаштовано).
    pub async fn google_login(&self) -> Option<bool> {
        if self.cookies_from_browser.lock().unwrap().is_empty() && self.cookies_file.lock().unwrap().is_empty() {
            return None;
        }
        self.refresh_cookies(false).await;
        let c = self.cookie_source().map(|p| read_cookies(&p)).unwrap_or_default();
        Some(c.contains_key("SAPISID") || c.contains_key("__Secure-3PAPISID"))
    }

    /// yt-dlp є? Якщо ні — на Windows завантажує його з GitHub у bin/ (з перевіркою SHA-256).
    pub async fn ensure_ytdlp(&self) -> Option<PathBuf> {
        if let Some(p) = self.ytdlp_path().filter(|p| p.is_file()) {
            return Some(p);
        }
        // одне завантаження за раз: warmup і перший виклик не качають файл удвох і не запускають недописаний exe
        let _g = self.ensure_lock.lock().await;
        if let Some(p) = self.ytdlp_path().filter(|p| p.is_file()) {
            return Some(p);
        }
        if let Some(p) = find_ytdlp() {
            *self.ytdlp.lock().unwrap() = Some(p.clone());
            return Some(p);
        }
        if !cfg!(windows) {
            tracing::error!("yt-dlp не знайдено — встановіть його (див. README)");
            return None;
        }
        tracing::info!("yt-dlp не знайдено — завантажую з GitHub");
        let dest = paths::bin_dir().join("yt-dlp.exe");
        match download_checked(&self.http, YTDLP_URL, Some((YTDLP_SUMS_URL, "yt-dlp.exe")), &dest).await {
            Ok(()) => {
                *self.ytdlp.lock().unwrap() = Some(dest.clone());
                Some(dest)
            }
            Err(e) => {
                tracing::error!("Не вдалося завантажити yt-dlp: {e}. Встановіть: winget install -e --id yt-dlp.yt-dlp");
                None
            }
        }
    }

    /// Deno потрібен yt-dlp, щоб YouTube віддавав робочі посилання на звук. Немає — завантажуємо в bin/
    /// (zip перевіряється за `*.zip.sha256sum` із того ж релізу й розпаковується лише при збігу).
    pub async fn ensure_deno(&self) {
        if self.deno.lock().unwrap().is_some() || !cfg!(windows) {
            return;
        }
        let _g = self.ensure_lock.lock().await;
        if self.deno.lock().unwrap().is_some() {
            return;
        }
        if let Some(p) = find_deno() {
            *self.deno.lock().unwrap() = Some(p);
            return;
        }
        tracing::info!("Deno не знайдено — завантажую з GitHub (потрібен yt-dlp для YouTube)");
        let zip = paths::bin_dir().join("deno-download.zip");
        let _ = std::fs::create_dir_all(paths::bin_dir());
        let url = format!("https://github.com/denoland/deno/releases/latest/download/{DENO_ZIP}");
        let sums = format!("{url}.sha256sum");
        if let Err(e) = download_checked(&self.http, &url, Some((sums.as_str(), DENO_ZIP)), &zip).await {
            tracing::warn!("Не вдалося завантажити Deno: {e}. Встановіть: winget install -e --id DenoLand.Deno");
            let _ = std::fs::remove_file(&zip);
            return;
        }
        let dest = paths::bin_dir().join("deno.exe");
        let res = tokio::task::spawn_blocking({
            let (zip, dest) = (zip.clone(), dest.clone());
            move || -> Result<(), String> {
                let f = std::fs::File::open(&zip).map_err(|e| e.to_string())?;
                let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
                let mut entry = z.by_name("deno.exe").map_err(|e| e.to_string())?;
                let tmp = dest.with_extension("tmp");
                let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
                drop(out);
                std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())
            }
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        let _ = std::fs::remove_file(&zip);
        match res {
            Ok(()) => {
                tracing::info!("Deno встановлено: {}", dest.display());
                *self.deno.lock().unwrap() = Some(dest);
            }
            Err(e) => tracing::warn!("Не вдалося розпакувати Deno: {e}"),
        }
    }

    /// Оновлює yt-dlp, якщо він наш (bin/) і не оновлювався тиждень. Займає один слот (не обидва),
    /// після невдачі повторює не частіше ніж раз на 6 годин. Для довгоживучого бота викликається
    /// у фоні з `ytdlp_with` (див. `kick_update`).
    pub async fn self_update_ytdlp(&self) {
        let Some(exe) = self.ytdlp_path() else { return };
        if !exe.starts_with(paths::bin_dir()) {
            return;
        }
        let stamp = paths::data_dir().join("yt-dlp-updated");
        let old = std::fs::metadata(&stamp).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|e| e.as_secs() > 7 * 86400).unwrap_or(true);
        if !old {
            return;
        }
        {
            let mut t = self.update_try.lock().unwrap();
            if t.map(|t| t.elapsed() < UPDATE_RETRY).unwrap_or(false) {
                return;
            }
            *t = Some(Instant::now());
        }
        let _slot = self.slots.acquire().await;
        let mut cmd = hidden(&exe);
        cmd.args(["-U", "--no-warnings"]);
        match run_output(cmd, Duration::from_secs(120)).await {
            Ok(Some(o)) if o.status.success() => {
                let _ = std::fs::write(&stamp, "");
                tracing::info!("yt-dlp: {}", first_line(&String::from_utf8_lossy(&o.stdout)));
            }
            _ => tracing::info!("Не вдалося оновити yt-dlp — спробую пізніше"),
        }
    }

    /// Треки поспіль не відтворюються: найчастіше YouTube щось змінив, а виправлення вже є в найсвіжішому yt-dlp.
    /// Оновлюємо одразу до nightly (його радять самі автори yt-dlp для YouTube), не частіше ніж раз на 30 хвилин.
    pub fn force_update(&self) {
        {
            let mut t = self.force_try.lock().unwrap();
            if t.is_some_and(|t| t.elapsed() < FORCE_UPDATE_RETRY) {
                return;
            }
            *t = Some(Instant::now());
        }
        let Some(me) = self.me.get().and_then(|w| w.upgrade()) else { return };
        tokio::spawn(async move {
            let Some(exe) = me.ytdlp_path() else { return };
            if !exe.starts_with(paths::bin_dir()) {
                tracing::warn!("yt-dlp встановлено не в папку бота ({}) — оновіть його вручну: yt-dlp -U", exe.display());
                return;
            }
            let _slot = me.slots.acquire().await;
            let mut cmd = hidden(&exe);
            cmd.args(["--update-to", "nightly", "--no-warnings"]);
            match run_output(cmd, Duration::from_secs(120)).await {
                Ok(Some(o)) if o.status.success() => {
                    let _ = std::fs::write(paths::data_dir().join("yt-dlp-updated"), "");
                    let out = String::from_utf8_lossy(&o.stdout);
                    tracing::info!("yt-dlp (термінове оновлення): {}", out.lines().last().unwrap_or("").trim());
                }
                Ok(Some(o)) => tracing::warn!("Не вдалося терміново оновити yt-dlp: {}", first_line(&String::from_utf8_lossy(&o.stderr))),
                _ => tracing::warn!("Не вдалося терміново оновити yt-dlp — спробую пізніше"),
            }
        });
    }

    /// Раз на кілька годин запускає перевірку оновлення yt-dlp у фоні (щоб бот, який працює тижнями, теж оновлювався).
    fn kick_update(&self) {
        if self.update_try.lock().unwrap().map(|t| t.elapsed() < UPDATE_RETRY).unwrap_or(false) {
            return;
        }
        let Some(me) = self.me.get().and_then(|w| w.upgrade()) else { return };
        tokio::spawn(async move { me.self_update_ytdlp().await });
    }

    /// Запуск yt-dlp. Повертає stdout або текст помилки.
    async fn ytdlp(&self, args: &[&str], timeout: u64) -> Result<String, String> {
        self.ytdlp_with(args, timeout, false).await
    }

    /// alt — запасний спосіб: без входу Google і з клієнтом YouTube, якому не потрібен JS.
    async fn ytdlp_with(&self, args: &[&str], timeout: u64, alt: bool) -> Result<String, String> {
        let exe = self.ensure_ytdlp().await.ok_or_else(|| "yt-dlp не знайдено".to_string())?;
        self.kick_update();
        if !alt {
            self.refresh_cookies(false).await;
        }
        let _slot = self.slots.acquire().await.map_err(|e| e.to_string())?;
        // кожен запуск — зі своєю копією cookies: yt-dlp переписує файл наприкінці, і два одночасні запуски могли б його зіпсувати
        let mut tmp_cookie = None;
        if let Some(src) = self.cookie_source().filter(|_| !alt) {
            let n = self.tmp_seq.fetch_add(1, Ordering::Relaxed);
            let tmp = paths::data_dir().join("tmp").join(format!("ck-{}-{n}.txt", std::process::id()));
            let _ = std::fs::create_dir_all(tmp.parent().unwrap());
            if std::fs::copy(&src, &tmp).is_ok() {
                tmp_cookie = Some(TmpFile(tmp));
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
        }
        let mut cmd = hidden(&exe);
        let xargs = if alt { ALT_EXTRACTOR_ARGS } else { "youtube:skip=hls,dash,translated_subs" };
        cmd.args(["--ignore-config", "--no-warnings", "--socket-timeout", "15", "--extractor-args", xargs]);
        // Deno у PATH: yt-dlp сам його знаходить і розв'язує захист YouTube (будь-яка версія yt-dlp)
        if let Some(dir) = self.deno.lock().unwrap().as_ref().and_then(|d| d.parent().map(Path::to_path_buf)) {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let mut parts = vec![dir];
            parts.extend(std::env::split_paths(&path));
            if let Ok(joined) = std::env::join_paths(parts) {
                cmd.env("PATH", joined);
            }
        }
        if let Some(c) = &tmp_cookie {
            cmd.arg("--cookies").arg(&c.0);
        }
        cmd.args(args);
        // `tmp_cookie` видалить копію cookies при будь-якому виході (також при обриві запиту)
        match run_output(cmd, Duration::from_secs(timeout)).await {
            Ok(Some(o)) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
            Ok(Some(o)) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
            Ok(None) => Err(format!("yt-dlp не відповів за {timeout} с")),
            Err(e) => Err(e.to_string()),
        }
    }

    async fn ytdlp_json(&self, args: &[&str], timeout: u64) -> Option<Value> {
        match self.ytdlp(args, timeout).await {
            Ok(out) => out.lines().rev().find(|l| l.trim_start().starts_with('{')).and_then(|l| serde_json::from_str(l).ok()),
            Err(e) => {
                let low = e.to_lowercase();
                if self.uses_login() && is_cookie_load_error(&low) {
                    tracing::warn!("Логін Google не спрацював ({}) — працюю без нього", first_line(&e));
                    self.mark_cookies_broken();
                    return Box::pin(self.ytdlp_json(args, timeout)).await;
                }
                tracing::warn!("yt-dlp: {}", first_line(&e));
                None
            }
        }
    }

    // ── InnerTube ──
    async fn innertube(&self, endpoint: &str, mut body: Value, auth: bool) -> Result<Value, MusicError> {
        let version = client_version();
        body["context"] = json!({"client": {"clientName": "WEB_REMIX", "clientVersion": version, "hl": "en", "gl": "UA"}});
        let mut rb = self
            .http
            .post(format!("{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false"))
            .header("User-Agent", UA)
            .header("Origin", ORIGIN)
            .header("X-Origin", ORIGIN)
            .header("Referer", format!("{ORIGIN}/"))
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", &version)
            .timeout(Duration::from_secs(15))
            .json(&body);
        if auth {
            let cookies = self.cookie_source().map(|p| read_cookies(&p)).unwrap_or_default();
            let sapisid = cookies.get("SAPISID").or_else(|| cookies.get("__Secure-3PAPISID")).cloned().ok_or(MusicError::LoginRequired)?;
            let header: Vec<String> = cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
            rb = rb
                .header("Cookie", header.join("; "))
                .header("Authorization", sapisid_hash(&sapisid, now_secs() as u64))
                .header("X-Goog-AuthUser", "0");
        }
        let r = rb.send().await.map_err(|e| MusicError::Other(e.to_string()))?;
        let status = r.status();
        // статус — до розбору тіла: 401/403/5xx часто приходять із HTML, а не з JSON
        if !status.is_success() {
            if auth && (status.as_u16() == 401 || status.as_u16() == 403) {
                return Err(MusicError::LoginRequired);
            }
            let body = r.text().await.unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&body).ok().and_then(|v| v["error"]["message"].as_str().map(String::from)).unwrap_or_default();
            return Err(MusicError::Other(format!("YouTube Music відповів {status}: {msg}")));
        }
        r.json().await.map_err(|e| MusicError::Other(e.to_string()))
    }

    /// Пошук без кешу. Друге значення — чи можна результат кешувати: відповідь запасного шляху (yt-dlp) — ні.
    async fn search_uncached(&self, query: &str, only_songs: bool, limit: usize) -> (Vec<Track>, bool) {
        let filters: &[&str] = if only_songs { &[PARAMS_SONGS] } else { &[PARAMS_SONGS, PARAMS_VIDEOS] };
        let mut found: Vec<Track> = Vec::new();
        // «Відео» додаються поряд із піснями (пісні — першими), а не лише коли пісень немає
        for params in filters {
            match self.innertube("search", json!({"query": query, "params": params}), false).await {
                Ok(v) => {
                    for t in parse_search(&v, limit) {
                        if !found.iter().any(|x| x.video_id == t.video_id) {
                            found.push(t);
                        }
                    }
                }
                Err(e) => tracing::warn!("Пошук YT Music не вдався: {e}"),
            }
        }
        if !found.is_empty() {
            return (found, true);
        }
        // запасний шлях — пошук YouTube через yt-dlp; результат не кешується, бо може бути «не піснею»
        let q = format!("ytsearch{limit}:{query}");
        let Some(v) = self.ytdlp_json(&["--flat-playlist", "-J", &q], 40).await else { return (vec![], false) };
        let mut found = flat_entries(&v, "request");
        if only_songs {
            found.retain(|t| (FALLBACK_SONG_MIN..=FALLBACK_SONG_MAX).contains(&t.duration));
        }
        (found, false)
    }

    pub async fn search(&self, query: &str, only_songs: bool) -> Vec<Track> {
        let key = (query.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" "), only_songs);
        if let Some((at, hit)) = self.search_cache.lock().unwrap().get(&key) {
            if now_secs() - at < SEARCH_TTL {
                return hit.clone();
            }
        }
        let (found, cacheable) = self.search_uncached(query, only_songs, 8).await;
        if cacheable && !found.is_empty() {
            {
                let mut c = self.search_cache.lock().unwrap();
                if c.len() >= SEARCH_LIMIT {
                    // найстаріший пошук іде з кешу
                    if let Some(oldest) = c.iter().min_by(|a, b| a.1 .0.total_cmp(&b.1 .0)).map(|(k, _)| k.clone()) {
                        c.remove(&oldest);
                    }
                }
                c.insert(key, (now_secs(), found.clone()));
            }
            // серіалізація й запис — поза async-задачею
            let items = self.search_cache_snapshot();
            let dir = self.cache_dir.clone();
            let _ = tokio::task::spawn_blocking(move || write_search_cache(&dir, &items)).await;
        }
        found
    }

    /// Схожі треки до заданого — «радіо» YouTube Music (жанр і звучання підбирає YouTube).
    pub async fn radio(&self, video_id: &str) -> Vec<Track> {
        match self.innertube("next", json!({"videoId": video_id, "playlistId": format!("RDAMVM{video_id}"), "isAudioOnly": true}), false).await {
            Ok(v) => parse_radio(&v).into_iter().filter(|t| t.video_id != video_id).collect(),
            Err(e) => {
                tracing::warn!("Радіо YouTube Music для {video_id} не вдалося: {e}");
                Vec::new()
            }
        }
    }

    /// Плейлисти на тему («Різдвяні», «лоуфай»): спершу добірки YouTube Music, потім плейлисти людей,
    /// а якщо YouTube Music нічого не дав — пошук плейлистів YouTube через yt-dlp.
    pub async fn search_playlists(&self, query: &str) -> Vec<FoundPlaylist> {
        let mut out: Vec<FoundPlaylist> = Vec::new();
        for params in PARAMS_PLAYLISTS {
            match self.innertube("search", json!({"query": query, "params": params}), false).await {
                Ok(v) => {
                    for p in parse_playlists(&v, 8) {
                        if !out.iter().any(|x| x.id == p.id) {
                            out.push(p);
                        }
                    }
                }
                Err(e) => tracing::warn!("Пошук плейлистів YT Music не вдався: {e}"),
            }
            if out.len() >= 6 {
                break;
            }
        }
        if out.is_empty() {
            let url = format!("https://www.youtube.com/results?search_query={}&sp=EgIQAw%3D%3D", urlencoding::encode(query));
            if let Some(v) = self.ytdlp_json(&["--flat-playlist", "-J", "--playlist-end", "8", &url], 60).await {
                for e in v["entries"].as_array().into_iter().flatten() {
                    let id = e["id"].as_str().or_else(|| e["url"].as_str().and_then(|u| PLAYLIST_RE.captures(u).and_then(|c| c.get(1)).map(|m| m.as_str()))).unwrap_or("");
                    if id.len() > 10 && !out.iter().any(|x| x.id == id) {
                        out.push(FoundPlaylist { id: id.into(), title: e["title"].as_str().unwrap_or("Плейлист").into(), info: e["channel"].as_str().or(e["uploader"].as_str()).unwrap_or("YouTube").into() });
                    }
                }
            }
        }
        out.truncate(6);
        out
    }

    /// Готує все наперед, щоб перший «!трек» і перший трек не чекали на ініціалізацію.
    pub async fn warmup(&self) {
        cleanup_tmp_cookies();
        self.ensure_ytdlp().await;
        self.ensure_deno().await;
        self.refresh_cookies(false).await;
        self.self_update_ytdlp().await;
    }

    /// Трек за посиланням YouTube. Канал відео часто не виконавець («ArtistVEVO», лейбл, перезалив),
    /// тож виконавця беремо з YouTube Music, якщо він це відео знає: інакше бан виконавця обходили б посиланням.
    pub async fn by_id(&self, video_id: &str) -> Option<Track> {
        let mut t = self.by_id_raw(video_id).await?;
        // той самий запит, що й для «радіо»: першим у списку YouTube Music повертає саме це відео
        match self.innertube("next", json!({"videoId": video_id, "playlistId": format!("RDAMVM{video_id}"), "isAudioOnly": true}), false).await {
            Ok(v) => {
                if let Some(m) = parse_radio(&v).into_iter().find(|x| x.video_id == video_id) {
                    if !m.artist.is_empty() {
                        t.artist = m.artist;
                    }
                }
            }
            Err(e) => tracing::info!("Виконавця для {video_id} з YouTube Music не отримано ({e}) — лишаю канал"),
        }
        Some(t)
    }

    async fn by_id_raw(&self, video_id: &str) -> Option<Track> {
        match self.innertube("player", json!({"videoId": video_id}), false).await {
            Ok(v) if v["videoDetails"]["videoId"].is_string() => {
                let vd = &v["videoDetails"];
                // пряма трансляція не має кінця: ліміт тривалості її б не зупинив
                if vd["isLive"].as_bool() == Some(true) || vd["isUpcoming"].as_bool() == Some(true) {
                    tracing::info!("Відео {video_id} — пряма трансляція, пропускаю");
                    return None;
                }
                let duration: u64 = vd["lengthSeconds"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
                if duration > 0 {
                    return Some(Track {
                        video_id: video_id.into(),
                        title: vd["title"].as_str().filter(|s| !s.is_empty()).unwrap_or("Без назви").into(),
                        artist: vd["author"].as_str().unwrap_or("").trim_end_matches(" - Topic").into(),
                        duration,
                        cover: best_cover(Some(&vd["thumbnail"]["thumbnails"]), video_id),
                        ..Default::default()
                    });
                }
                // тривалість невідома — беремо її з yt-dlp нижче
            }
            Ok(_) => {}
            Err(e) => tracing::info!("Дані треку {video_id} не отримано ({e}) — пробую yt-dlp"),
        }
        let url = format!("https://www.youtube.com/watch?v={video_id}");
        let v = self.ytdlp_json(&["-J", "--skip-download", "--no-playlist", &url], 60).await?;
        if is_live_entry(&v) {
            tracing::info!("Відео {video_id} — пряма трансляція, пропускаю");
            return None;
        }
        let duration = v["duration"].as_f64().unwrap_or(0.0) as u64;
        if duration == 0 {
            tracing::info!("Відео {video_id}: тривалість невідома, пропускаю");
            return None;
        }
        Some(Track {
            video_id: video_id.into(),
            title: v["track"].as_str().or(v["title"].as_str()).unwrap_or("Без назви").into(),
            artist: v["artist"].as_str().or(v["uploader"].as_str()).unwrap_or("").into(),
            duration,
            cover: best_cover(Some(&v["thumbnails"]), video_id),
            ..Default::default()
        })
    }

    /// Пряме посилання на аудіо і http-заголовки для mpv.
    pub async fn resolve_stream(&self, track: &Track) -> Option<(String, HashMap<String, String>, u64)> {
        let alt = now_secs() < *self.alt_until.lock().unwrap();
        self.resolve_stream_with(track, alt).await
    }

    /// Запасне посилання: коли звичайне не відтворилось у mpv.
    pub async fn resolve_stream_alt(&self, track: &Track) -> Option<(String, HashMap<String, String>, u64)> {
        self.resolve_stream_with(track, true).await
    }

    /// Звичайні посилання не грають — годину беремо звук запасним способом.
    pub fn stream_failed(&self) {
        let mut u = self.alt_until.lock().unwrap();
        if now_secs() > *u {
            tracing::warn!(
                "Звук зі звичайного посилання не відтворюється — годину беру його без входу Google{}",
                if self.deno.lock().unwrap().is_none() { " (Deno ще не встановлено)" } else { "" }
            );
        }
        *u = now_secs() + ALT_FOR;
    }

    async fn resolve_stream_with(&self, track: &Track, alt: bool) -> Option<(String, HashMap<String, String>, u64)> {
        let url = track.url();
        let args = ["--no-playlist", "-f", "bestaudio[acodec=opus]/bestaudio/best", "-O", "%(.{url,duration,http_headers,requested_formats})j", url.as_str()];
        let v = if alt {
            match self.ytdlp_with(&args, 60, true).await {
                Ok(out) => out.lines().rev().find(|l| l.trim_start().starts_with('{')).and_then(|l| serde_json::from_str::<Value>(l).ok()),
                Err(e) => {
                    tracing::warn!("yt-dlp (запасний спосіб): {}", first_line(&e));
                    None
                }
            }
        } else {
            self.ytdlp_json(&args, 60).await
        }?;
        let link = v["url"].as_str().or_else(|| v["requested_formats"][0]["url"].as_str())?.to_string();
        let headers = v["http_headers"].as_object().map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect()).unwrap_or_default();
        Some((link, headers, v["duration"].as_f64().unwrap_or(0.0) as u64))
    }

    pub async fn playlist(&self, playlist: &str, shuffle: bool) -> Vec<Track> {
        if playlist.trim().is_empty() {
            return vec![];
        }
        let pid = PLAYLIST_RE.captures(playlist).map(|c| c[1].to_string()).unwrap_or_else(|| playlist.trim().to_string());
        // спершу кеш: музика починає грати одразу, без очікування на YouTube
        let mut out = match load_cached_playlist(&self.cache_dir, &pid) {
            Some((saved_at, tracks)) => {
                if now_secs() - saved_at > PLAYLIST_REFRESH {
                    self.refresh_in_background(&pid);
                }
                tracing::info!("Фоновий плейлист із кешу: {} треків", tracks.len());
                tracks
            }
            None => self.fetch_playlist(&pid).await,
        };
        if shuffle {
            use rand::seq::SliceRandom;
            out.shuffle(&mut rand::rng());
        }
        out
    }

    /// Перші PLAYLIST_LIMIT треків плейлиста з YouTube Music; результат іде в кеш.
    async fn fetch_playlist(&self, pid: &str) -> Vec<Track> {
        let url = format!("https://music.youtube.com/playlist?list={pid}");
        let end = PLAYLIST_LIMIT.to_string();
        let Some(v) = self.ytdlp_json(&["--flat-playlist", "-J", "--playlist-end", &end, &url], 120).await else { return vec![] };
        let out: Vec<Track> = flat_entries(&v, "fallback").into_iter().take(PLAYLIST_LIMIT).collect();
        if !out.is_empty() {
            save_cached_playlist(&self.cache_dir, pid, &out);
        }
        tracing::info!("Фоновий плейлист: {} треків (збережено в кеш на 7 днів)", out.len());
        out
    }

    fn refresh_in_background(&self, pid: &str) {
        let Some(me) = self.me.get().and_then(|w| w.upgrade()) else { return };
        if !self.refreshing.lock().unwrap().insert(pid.to_string()) {
            return; // уже оновлюється
        }
        let pid = pid.to_string();
        tokio::spawn(async move {
            me.fetch_playlist(&pid).await;
            me.refreshing.lock().unwrap().remove(&pid);
        });
    }

    pub async fn playlist_title(&self, playlist_id: &str) -> Option<String> {
        let url = format!("https://music.youtube.com/playlist?list={playlist_id}");
        let v = self.ytdlp_json(&["--flat-playlist", "-J", "--playlist-end", "1", &url], 30).await?;
        v["title"].as_str().filter(|s| !s.is_empty()).map(String::from)
    }

    /// Лайк (або зняти лайк) у вашому акаунті YouTube Music.
    pub async fn rate(&self, video_id: &str, like: bool) -> Result<(), MusicError> {
        self.refresh_cookies(false).await;
        if self.cookie_source().is_none() {
            return Err(MusicError::LoginRequired);
        }
        let endpoint = if like { "like/like" } else { "like/removelike" };
        match self.innertube(endpoint, json!({"target": {"videoId": video_id}}), true).await {
            Err(MusicError::LoginRequired) => {
                // можливо, cookies застаріли — переносимо вхід з браузера ще раз
                self.refresh_cookies(true).await;
                self.innertube(endpoint, json!({"target": {"videoId": video_id}}), true).await.map(|_| ())
            }
            r => r.map(|_| ()),
        }
    }
}

/// Пряма трансляція (або її анонс) за полями yt-dlp.
fn is_live_entry(e: &Value) -> bool {
    e["is_live"].as_bool() == Some(true) || matches!(e["live_status"].as_str(), Some("is_live" | "is_upcoming"))
}

/// Приватні та видалені відео в плейлисті: yt-dlp показує їх із заглушкою замість назви.
fn is_unavailable_entry(e: &Value, title: &str) -> bool {
    let t = title.trim().to_lowercase();
    matches!(t.as_str(), "[private video]" | "[deleted video]" | "[unavailable video]") || e["availability"].as_str() == Some("private")
}

fn flat_entries(v: &Value, source: &str) -> Vec<Track> {
    v["entries"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let vid = e["id"].as_str().filter(|id| id.len() == 11)?;
                    let title = e["title"].as_str().unwrap_or("Без назви");
                    if is_unavailable_entry(e, title) || is_live_entry(e) {
                        return None;
                    }
                    let duration = e["duration"].as_f64().unwrap_or(0.0) as u64;
                    // результат пошуку без тривалості обійшов би ліміт довжини
                    if source == "request" && duration == 0 {
                        return None;
                    }
                    Some(Track {
                        video_id: vid.into(),
                        title: title.into(),
                        artist: e["uploader"].as_str().or(e["channel"].as_str()).unwrap_or("").trim_end_matches(" - Topic").into(),
                        duration,
                        cover: best_cover(Some(&e["thumbnails"]), vid),
                        source: source.into(),
                        ..Default::default()
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Справжня помилка завантаження cookies (а не відмова YouTube для конкретного відео): текст yt-dlp у нижньому регістрі.
/// «Use --cookies-from-browser or --cookies for the authentication» тут навмисно не рахується.
fn is_cookie_load_error(low: &str) -> bool {
    low.contains("failed to decrypt")
        || low.contains("netscape")
        || low.contains("cookie database")
        || (low.contains("could not find") && low.contains("cookies"))
        || (low.contains("could not copy") && low.contains("cookie"))
}

pub fn first_line(s: &str) -> String {
    s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(300).collect()
}

/// Завантажує файл (з переходами за посиланнями) і кладе його на місце лише цілим.
pub async fn download(http: &reqwest::Client, url: &str, dest: &Path) -> Result<(), String> {
    download_verified(http, url, dest, None).await
}

/// Те саме, але з перевіркою SHA-256 (hex). Файл під час завантаження лежить як `.part`;
/// при невідповідності суми він видаляється, і `dest` не з'являється (не запускається нічого неперевіреного).
pub async fn download_verified(http: &reqwest::Client, url: &str, dest: &Path, expected_sha256: Option<&str>) -> Result<(), String> {
    use futures::StreamExt;
    use tokio::io::AsyncWriteExt;
    let r = http.get(url).header("User-Agent", "pipabobik").timeout(Duration::from_secs(600)).send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status()));
    }
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = dest.with_extension("part");
    let res: Result<String, String> = async {
        let mut f = tokio::fs::File::create(&tmp).await.map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        let mut s = r.bytes_stream();
        while let Some(chunk) = s.next().await {
            let chunk = chunk.map_err(|e| e.to_string())?;
            hasher.update(&chunk);
            f.write_all(&chunk).await.map_err(|e| e.to_string())?;
        }
        f.flush().await.map_err(|e| e.to_string())?;
        Ok(hex::encode(hasher.finalize()))
    }
    .await;
    let actual = match res {
        Ok(h) => h,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if let Some(want) = expected_sha256 {
        if !actual.eq_ignore_ascii_case(want.trim()) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("SHA-256 не збігається (очікувалось {}, отримано {actual}) — файл видалено", want.trim()));
        }
    }
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Знаходить суму SHA-256 для файлу `name` у тексті формату `sha256sum` («<hash>  <ім'я>»).
/// Файл із єдиною «голою» сумою (без імені) теж підходить.
pub fn parse_checksum(text: &str, name: &str) -> Option<String> {
    let mut bare = None;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let Some(h) = it.next().filter(|h| is_sha256_hex(h)) else { continue };
        match it.next() {
            Some(f) if f.trim_start_matches('*').trim_start_matches("./") == name => return Some(h.to_lowercase()),
            Some(_) => {}
            None => bare = Some(h.to_lowercase()),
        }
    }
    bare
}

/// Завантажує файл і, якщо вдалося отримати офіційну суму (`sums` = (посилання на файл сум, ім'я файлу в ньому)),
/// звіряє SHA-256. Немає суми — безпечна деградація: попередження в лог і завантаження без перевірки
/// (щоб не ламати перший запуск, коли GitHub тимчасово не віддає файл сум).
async fn download_checked(http: &reqwest::Client, url: &str, sums: Option<(&str, &str)>, dest: &Path) -> Result<(), String> {
    let mut expected = None;
    if let Some((sums_url, name)) = sums {
        let text = async {
            let r = http.get(sums_url).header("User-Agent", "pipabobik").timeout(Duration::from_secs(30)).send().await.map_err(|e| e.to_string())?;
            if !r.status().is_success() {
                return Err(format!("HTTP {}", r.status()));
            }
            r.text().await.map_err(|e| e.to_string())
        }
        .await;
        match text.map_err(|e| e.to_string()).and_then(|t| parse_checksum(&t, name).ok_or_else(|| format!("у файлі сум немає запису для {name}"))) {
            Ok(h) => expected = Some(h),
            Err(e) => tracing::warn!("Офіційну суму SHA-256 для {name} не отримано ({e}) — файл буде встановлено без перевірки"),
        }
    }
    download_verified(http, url, dest, expected.as_deref()).await
}

#[cfg(test)]
mod playlist_search_tests {
    use super::*;

    #[test]
    fn parses_radio_tracks() {
        let item = |id: &str, title: &str, by: &str, len: &str| json!({"playlistPanelVideoRenderer": {
            "videoId": id, "title": {"runs": [{"text": title}]},
            "longBylineText": {"runs": [{"text": by}, {"text": " • "}, {"text": "Альбом"}, {"text": " • "}, {"text": "2019"}]},
            "lengthText": {"runs": [{"text": len}]},
            "thumbnail": {"thumbnails": [{"url": "https://lh3.googleusercontent.com/x=w60-h60", "width": 60, "height": 60}]}}});
        let data = json!({"contents": {"singleColumnMusicWatchNextResultsRenderer": {"tabbedRenderer": {"watchNextTabbedResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"musicQueueRenderer": {"content": {"playlistPanelRenderer": {"contents": [
            item("seed0000000", "Шум", "Go_A", "3:01"), item("aaaaaaaaaaa", "Плакала", "KAZKA", "3:20"), item("aaaaaaaaaaa", "дубль", "x", "1:00"), item("bbbbbbbbbbb", "Обійми", "Океан Ельзи", "4:02")
        ]}}}}}}]}}}}});
        let got = parse_radio(&data);
        assert_eq!(got.iter().map(|t| t.video_id.as_str()).collect::<Vec<_>>(), vec!["seed0000000", "aaaaaaaaaaa", "bbbbbbbbbbb"]);
        assert_eq!(got[1].artist, "KAZKA");
        assert_eq!(got[1].duration, 200);
        assert_eq!(got[2].title, "Обійми");
    }

    #[test]
    fn parses_playlist_results_and_skips_songs() {
        let pl = |browse: &str, title: &str, info: &str| json!({"musicResponsiveListItemRenderer": {
            "navigationEndpoint": {"browseEndpoint": {"browseId": browse}},
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": title}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Playlist"}, {"text": " • "}, {"text": info}]}}}
            ]}});
        let overlay_only = json!({"musicResponsiveListItemRenderer": {
            "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {"playNavigationEndpoint": {"watchPlaylistEndpoint": {"playlistId": "RDCLAK5uy_xmas123456"}}}}}},
            "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Christmas Hits"}]}}}]}});
        let song = json!({"musicResponsiveListItemRenderer": {"playlistItemData": {"videoId": "abcdefghijk"},
            "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Щедрик"}]}}}]}});
        let data = json!({"contents": {"tabbedSearchResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": [
            {"musicShelfRenderer": {"contents": [pl("VLPLxmas0000000001", "Різдвяні пісні", "YouTube Music • 60 songs"), song, overlay_only, pl("VLPLxmas0000000001", "дубль", "")]}}
        ]}}}}]}}});
        let got = parse_playlists(&data, 8);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], FoundPlaylist { id: "PLxmas0000000001".into(), title: "Різдвяні пісні".into(), info: "YouTube Music • 60 songs".into() });
        assert_eq!(got[1].id, "RDCLAK5uy_xmas123456");
        assert_eq!(got[1].title, "Christmas Hits");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Value {
        json!({"text": text})
    }
    fn link(text: &str, page: &str) -> Value {
        json!({"text": text, "navigationEndpoint": {"browseEndpoint": {"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": page}}}}})
    }

    #[test]
    fn parses_search_results() {
        let item = json!({"musicResponsiveListItemRenderer": {
            "playlistItemData": {"videoId": "abcdefghijk"},
            "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url": "https://lh3.googleusercontent.com/x=w60-h60", "width": 60, "height": 60}]}}},
            "badges": [{"musicInlineBadgeRenderer": {"icon": {"iconType": "MUSIC_EXPLICIT_BADGE"}}}],
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [run("Обійми")]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                    link("Okean Elzy", "MUSIC_PAGE_TYPE_ARTIST"), run(" & "), link("Хтось", "MUSIC_PAGE_TYPE_ARTIST"),
                    run(" • "), link("Міра", "MUSIC_PAGE_TYPE_ALBUM"), run(" • "), run("4:21")]}}}
            ]}});
        let plain = json!({"musicResponsiveListItemRenderer": {
            "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {"playNavigationEndpoint": {"watchEndpoint": {"videoId": "zzzzzzzzzzz"}}}}}},
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [run("Live")]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [run("Song"), run(" • "), run("Artist X"), run(" • "), run("1:02:03")]}}}
            ]}});
        let data = json!({"contents": {"tabbedSearchResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": [
            {"musicCardShelfRenderer": {"contents": [{"musicResponsiveListItemRenderer": {"playlistItemData": {"videoId": "topcardxxxx"}, "flexColumns": []}}]}},
            {"musicShelfRenderer": {"contents": [item, plain]}}]}}}}]}}});
        let t = parse_search(&data, 8);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].video_id, "abcdefghijk");
        assert_eq!(t[0].artist, "Okean Elzy, Хтось");
        assert_eq!(t[0].album, "Міра");
        assert_eq!(t[0].duration, 261);
        assert!(t[0].explicit);
        assert!(t[0].cover.ends_with("=w544-h544"));
        assert_eq!(t[1].artist, "Artist X");
        assert_eq!(t[1].duration, 3723);
        assert_eq!(t[1].cover, "https://i.ytimg.com/vi/zzzzzzzzzzz/mqdefault.jpg");
    }

    #[test]
    fn cookies_and_hash() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.txt");
        std::fs::write(&p, "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tabc\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tq\n.google.com\tTRUE\t/\tTRUE\t0\tNID\tz\n").unwrap();
        let c = read_cookies(&p);
        assert_eq!(c.get("SAPISID").map(String::as_str), Some("abc"));
        assert_eq!(c.get("SID").map(String::as_str), Some("q"));
        assert!(!c.contains_key("NID"));
        assert_eq!(sapisid_hash("abc", 1), "SAPISIDHASH 1_".to_string() + &hex::encode(Sha1::digest("1 abc https://music.youtube.com")));
    }

    #[test]
    fn flat() {
        let v = json!({"entries": [{"id": "abcdefghijk", "title": "T", "channel": "A - Topic", "duration": 200.0}, {"id": "short"}]});
        let t = flat_entries(&v, "fallback");
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].artist, "A");
        assert_eq!(t[0].source, "fallback");
    }

    #[test]
    fn playlist_cache_lives_seven_days_and_keeps_100() {
        let dir = tempfile::tempdir().unwrap();
        let tracks: Vec<Track> = (0..150).map(|i| Track::new(&format!("id{i:09}"), &format!("T{i}"))).collect();
        save_cached_playlist(dir.path(), "LM", &tracks);
        let (_, got) = load_cached_playlist(dir.path(), "LM").unwrap();
        assert_eq!(got.len(), PLAYLIST_LIMIT);
        // кеш старший за 7 днів не використовується
        let path = playlist_file(dir.path(), "LM");
        let mut c: CachedPlaylist = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        c.saved_at -= CACHE_TTL + 10.0;
        std::fs::write(&path, serde_json::to_string(&c).unwrap()).unwrap();
        assert!(load_cached_playlist(dir.path(), "LM").is_none());
        assert!(playlist_file(dir.path(), "../../x").ends_with("x.json"));
    }

    #[test]
    fn search_cache_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let m = MusicSource { cache_dir: dir.path().to_path_buf(), ..MusicSource::new("", "", reqwest::Client::new()) };
        m.search_cache.lock().unwrap().insert(("обійми".into(), true), (now_secs(), vec![Track::new("abcdefghijk", "Обійми")]));
        m.save_search_cache();
        let m2 = MusicSource { cache_dir: dir.path().to_path_buf(), ..MusicSource::new("", "", reqwest::Client::new()) };
        m2.load_search_cache();
        assert_eq!(m2.search_cache.lock().unwrap().len(), 1);
    }

    #[test]
    fn checksum_lines_are_parsed() {
        let h1 = "a".repeat(64);
        let h2 = "B".repeat(64);
        let text = format!("{h1}  yt-dlp\n{h2} *yt-dlp.exe\nnot a hash  x\n");
        assert_eq!(parse_checksum(&text, "yt-dlp.exe"), Some("b".repeat(64)));
        assert_eq!(parse_checksum(&text, "other.exe"), None);
        assert_eq!(parse_checksum(&format!("{h1}\n"), "deno.zip"), Some(h1.clone()));
        assert_eq!(parse_checksum(&format!("{h1}  ./deno.zip\n"), "deno.zip"), Some(h1));
    }

    #[test]
    fn cookie_errors_are_only_real_cookie_load_failures() {
        assert!(is_cookie_load_error("error: could not find firefox cookies database in x"));
        assert!(is_cookie_load_error("failed to decrypt with dpapi"));
        assert!(!is_cookie_load_error("sign in to confirm your age. use --cookies-from-browser or --cookies for the authentication"));
        assert!(!is_cookie_load_error("private video. sign in if you've been granted access"));
    }

    #[test]
    fn flat_entries_skip_private_deleted_live_and_zero_duration_search() {
        let v = json!({"entries": [
            {"id": "abcdefghijk", "title": "[Private video]", "duration": 100.0},
            {"id": "abcdefghijl", "title": "[Deleted video]"},
            {"id": "abcdefghijm", "title": "Live", "live_status": "is_live", "duration": 100.0},
            {"id": "abcdefghijn", "title": "No duration"},
            {"id": "abcdefghijo", "title": "Ok", "duration": 200.0}
        ]});
        let t = flat_entries(&v, "request");
        assert_eq!(t.iter().map(|x| x.video_id.as_str()).collect::<Vec<_>>(), vec!["abcdefghijo"]);
        // у плейлисті відео без тривалості лишається (воно не пошук), приватні й лайви — ні
        let t = flat_entries(&v, "fallback");
        assert_eq!(t.iter().map(|x| x.video_id.as_str()).collect::<Vec<_>>(), vec!["abcdefghijn", "abcdefghijo"]);
    }

    #[test]
    fn client_version_follows_the_date() {
        let d = chrono::NaiveDate::from_ymd_opt(2026, 3, 9).unwrap();
        assert_eq!(client_version_on(d), "1.20260309.01.00");
    }

    #[test]
    fn broken_search_cache_is_quarantined() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("search.json"), "{oops").unwrap();
        let m = MusicSource { cache_dir: dir.path().to_path_buf(), ..MusicSource::new("", "", reqwest::Client::new()) };
        m.load_search_cache();
        assert_eq!(std::fs::read_to_string(dir.path().join("search.json.bad")).unwrap(), "{oops");
    }

    #[test]
    fn cookies_broken_flag_expires() {
        let m = MusicSource::new("firefox", "", reqwest::Client::new());
        assert!(!m.cookies_broken());
        m.mark_cookies_broken();
        assert!(m.cookies_broken());
        *m.cookies_broken_until.lock().unwrap() = Some(Instant::now() - Duration::from_secs(1));
        assert!(!m.cookies_broken());
    }

    #[tokio::test]
    async fn run_output_returns_none_on_timeout() {
        let mut cmd = hidden(if cfg!(windows) { "ping" } else { "sleep" });
        if cfg!(windows) {
            cmd.args(["-n", "6", "127.0.0.1"]);
        } else {
            cmd.arg("5");
        }
        assert!(run_output(cmd, Duration::from_millis(300)).await.unwrap().is_none());
    }
}
