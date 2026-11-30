//! Глядачі: що кожен замовляв і дослухав, улюблені треки, смак для `!порада`.
//!
//! Дешево: один файл data/viewers.json, записується раз на хвилину (лише якщо щось змінилось).
//! Улюблені — простий підрахунок: трек, який глядач замовив і дослухав двічі, стає улюбленим сам;
//! або глядач додає його командою під час пісні.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::rufilter::norm;
use crate::track::{now_secs, Track};

/// Скільки разів дослухати замовлений трек, щоб він сам став улюбленим.
pub const FAV_AFTER: u32 = 2;
const MAX_TRACKS: usize = 300;
const MAX_USERS: usize = 5000;
/// Порада діє стільки секунд: «!трек порада» замовляє саме її.
const ADVICE_TTL: f64 = 120.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Entry {
    pub video_id: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub duration: u64,
    /// Скільки разів замовлений трек дограв до кінця.
    #[serde(default)]
    pub played: u32,
    /// Скільки разів замовляв.
    #[serde(default)]
    pub ordered: u32,
    /// Додав в улюблені сам (командою).
    #[serde(default)]
    pub fav: bool,
    #[serde(default)]
    pub last: f64,
}

impl Entry {
    pub fn is_fav(&self) -> bool {
        self.fav || self.played >= FAV_AFTER
    }
    /// Вага для смаку: улюблені й часто дослухані важать більше, давні — менше (півроку — удвічі).
    pub fn score(&self, now: f64) -> f64 {
        let base = self.played as f64 + 0.5 * self.ordered as f64 + if self.fav { 3.0 } else { 0.0 };
        let age_days = ((now - self.last) / 86400.0).max(0.0);
        base * 0.5f64.powf(age_days / 180.0)
    }
    pub fn track(&self) -> Track {
        Track { video_id: self.video_id.clone(), title: self.title.clone(), artist: self.artist.clone(), cover: self.cover.clone(), duration: self.duration, ..Default::default() }
    }
    pub fn label(&self) -> String {
        self.track().label()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Viewer {
    #[serde(default)]
    pub login: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tracks: Vec<Entry>,
    #[serde(default)]
    pub last: f64,
}

impl Viewer {
    fn entry(&mut self, t: &Track) -> &mut Entry {
        let i = match self.tracks.iter().position(|e| e.video_id == t.video_id) {
            Some(i) => i,
            None => {
                self.tracks.push(Entry { video_id: t.video_id.clone(), title: t.title.clone(), artist: t.artist.clone(), cover: t.cover.clone(), duration: t.duration, ..Default::default() });
                self.tracks.len() - 1
            }
        };
        let e = &mut self.tracks[i];
        if !t.title.is_empty() {
            e.title = t.title.clone();
            e.artist = t.artist.clone();
        }
        if !t.cover.is_empty() {
            e.cover = t.cover.clone();
        }
        e.last = now_secs();
        e
    }
    /// Забагато треків — прибираємо найменш вагомі (улюблені лишаються).
    fn trim(&mut self) {
        if self.tracks.len() <= MAX_TRACKS {
            return;
        }
        let now = now_secs();
        self.tracks.sort_by(|a, b| (b.is_fav(), b.score(now)).partial_cmp(&(a.is_fav(), a.score(now))).unwrap_or(std::cmp::Ordering::Equal));
        self.tracks.truncate(MAX_TRACKS);
    }
}

/// Кандидати для поради: «радіо» кількох улюблених треків глядача → найсхожіші першими.
/// Трек, що є в радіо кількох улюблених одразу, важить більше; ближче до початку радіо — схожіше;
/// знайомий глядачеві виконавець — бонус. Уже чуте (`skip`) відкидається.
pub fn rank_radio(radios: &[Vec<Track>], skip: &HashSet<String>, artists: &HashMap<String, f64>) -> Vec<Track> {
    let mut score: HashMap<String, (Track, f64)> = HashMap::new();
    for radio in radios {
        for (rank, t) in radio.iter().take(25).enumerate() {
            if skip.contains(&t.video_id) || t.video_id.len() != 11 {
                continue;
            }
            let close = 1.0 - rank as f64 / 25.0;
            let known = crate::rufilter::split_artists(&t.artist).iter().map(|a| artists.get(&norm(a)).copied().unwrap_or(0.0)).fold(0.0, f64::max);
            let e = score.entry(t.video_id.clone()).or_insert((t.clone(), 0.0));
            e.1 += 2.0 + close + 1.5 * known;
        }
    }
    let mut ranked: Vec<(Track, f64)> = score.into_values().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    ranked.into_iter().map(|x| x.0).collect()
}

#[derive(Default, Serialize, Deserialize)]
struct Data {
    #[serde(default)]
    users: HashMap<String, Viewer>,
}

pub struct Viewers {
    path: PathBuf,
    d: Mutex<Data>,
    dirty: AtomicBool,
    /// Остання порада кожному глядачу: (трек, коли) — для «!трек порада».
    advice: Mutex<HashMap<String, (Track, f64)>>,
    /// Що вже радили (щоб наступна порада була іншою).
    advised: Mutex<HashMap<String, Vec<String>>>,
}

impl Viewers {
    pub fn load(data_dir: &std::path::Path) -> Self {
        let path = data_dir.join("viewers.json");
        let d = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Data>(&s).ok()).unwrap_or_default();
        Self { path, d: Mutex::new(d), dirty: AtomicBool::new(false), advice: Mutex::new(HashMap::new()), advised: Mutex::new(HashMap::new()) }
    }

    pub fn save_if_dirty(&self) {
        if !self.dirty.swap(false, Ordering::SeqCst) {
            return;
        }
        let text = serde_json::to_string(&*self.d.lock().unwrap()).unwrap_or_default();
        let tmp = self.path.with_extension("json.tmp");
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &self.path)).is_err() {
            self.dirty.store(true, Ordering::SeqCst); // спробуємо наступного разу
        }
    }

    fn with_user<R>(&self, uid: &str, login: &str, name: &str, f: impl FnOnce(&mut Viewer) -> R) -> R {
        let mut d = self.d.lock().unwrap();
        if !d.users.contains_key(uid) && d.users.len() >= MAX_USERS {
            // місця нема — забуваємо того, хто найдавніше заходив
            if let Some(old) = d.users.iter().min_by(|a, b| a.1.last.partial_cmp(&b.1.last).unwrap_or(std::cmp::Ordering::Equal)).map(|x| x.0.clone()) {
                d.users.remove(&old);
            }
        }
        let v = d.users.entry(uid.to_string()).or_default();
        if !login.is_empty() {
            v.login = login.to_lowercase();
        }
        if !name.is_empty() {
            v.name = name.to_string();
        }
        v.last = now_secs();
        let r = f(v);
        v.trim();
        self.dirty.store(true, Ordering::SeqCst);
        r
    }

    /// Глядач замовив трек.
    pub fn ordered(&self, uid: &str, login: &str, name: &str, t: &Track) {
        if uid.is_empty() || t.video_id.is_empty() {
            return;
        }
        self.with_user(uid, login, name, |v| v.entry(t).ordered += 1);
    }

    /// Замовлений трек дограв до кінця. Повертає true, якщо щойно став улюбленим.
    pub fn played(&self, t: &Track) -> bool {
        if t.requested_by_id.is_empty() || t.video_id.is_empty() || t.source != "request" {
            return false;
        }
        self.with_user(&t.requested_by_id, "", &t.requested_by, |v| {
            let e = v.entry(t);
            let was = e.is_fav();
            e.played += 1;
            !was && e.is_fav()
        })
    }

    /// Глядач сам додав трек в улюблені. Повертає false, якщо він уже там був.
    pub fn add_fav(&self, uid: &str, login: &str, name: &str, t: &Track) -> bool {
        self.with_user(uid, login, name, |v| {
            let e = v.entry(t);
            let was = e.fav;
            e.fav = true;
            !was
        })
    }

    /// Улюблені глядача — від найвагоміших.
    pub fn favorites(&self, uid: &str) -> Vec<Entry> {
        let now = now_secs();
        let d = self.d.lock().unwrap();
        let mut favs: Vec<Entry> = d.users.get(uid).map(|v| v.tracks.iter().filter(|e| e.is_fav()).cloned().collect()).unwrap_or_default();
        favs.sort_by(|a, b| b.score(now).partial_cmp(&a.score(now)).unwrap_or(std::cmp::Ordering::Equal));
        favs
    }

    /// Усе, що глядач замовляв, — від найвагомішого (для смаку, коли улюблених ще мало).
    pub fn history(&self, uid: &str) -> Vec<Entry> {
        let now = now_secs();
        let d = self.d.lock().unwrap();
        let mut all: Vec<Entry> = d.users.get(uid).map(|v| v.tracks.clone()).unwrap_or_default();
        all.sort_by(|a, b| b.score(now).partial_cmp(&a.score(now)).unwrap_or(std::cmp::Ordering::Equal));
        all
    }

    pub fn known_ids(&self, uid: &str) -> HashSet<String> {
        self.d.lock().unwrap().users.get(uid).map(|v| v.tracks.iter().map(|e| e.video_id.clone()).collect()).unwrap_or_default()
    }

    /// Виконавці, яких глядач слухає, з вагою 0…1 (нормалізовані імена).
    pub fn artists(&self, uid: &str) -> HashMap<String, f64> {
        let now = now_secs();
        let mut w: HashMap<String, f64> = HashMap::new();
        for e in self.history(uid) {
            for a in crate::rufilter::split_artists(&e.artist) {
                *w.entry(norm(&a)).or_default() += e.score(now).max(0.3);
            }
        }
        let max = w.values().cloned().fold(0.0, f64::max).max(1e-9);
        w.into_iter().map(|(k, v)| (k, v / max)).collect()
    }

    /// Найпопулярніші треки каналу (сума дослуханих замовлень усіх глядачів).
    pub fn channel_top(&self, n: usize) -> Vec<(Entry, u32)> {
        let d = self.d.lock().unwrap();
        let mut agg: HashMap<String, (Entry, u32, HashSet<String>)> = HashMap::new();
        for (uid, v) in &d.users {
            for e in &v.tracks {
                let a = agg.entry(e.video_id.clone()).or_insert_with(|| (e.clone(), 0, HashSet::new()));
                a.1 += e.played.max(e.ordered.min(1));
                a.2.insert(uid.clone());
            }
        }
        let mut list: Vec<(Entry, u32)> = agg.into_values().map(|(e, n, who)| (e, n + who.len() as u32)).collect();
        list.sort_by(|a, b| b.1.cmp(&a.1));
        list.truncate(n);
        list
    }

    pub fn set_advice(&self, uid: &str, t: Track) {
        self.advised.lock().unwrap().entry(uid.to_string()).or_default().push(t.video_id.clone());
        let mut a = self.advised.lock().unwrap();
        if let Some(l) = a.get_mut(uid) {
            if l.len() > 30 {
                l.drain(..l.len() - 30);
            }
        }
        self.advice.lock().unwrap().insert(uid.to_string(), (t, now_secs()));
    }
    pub fn advised(&self, uid: &str) -> HashSet<String> {
        self.advised.lock().unwrap().get(uid).map(|l| l.iter().cloned().collect()).unwrap_or_default()
    }
    /// Порада, яку можна замовити «!трек порада» (діє 2 хвилини).
    pub fn take_advice(&self, uid: &str) -> Option<Track> {
        let mut a = self.advice.lock().unwrap();
        let (t, at) = a.get(uid)?.clone();
        if now_secs() - at > ADVICE_TTL {
            a.remove(uid);
            return None;
        }
        a.remove(uid);
        Some(t)
    }

    // ── для застосунку ──
    pub fn summary(&self, limit: usize) -> Value {
        let now = now_secs();
        let d = self.d.lock().unwrap();
        let mut users: Vec<(&String, &Viewer)> = d.users.iter().collect();
        users.sort_by(|a, b| b.1.last.partial_cmp(&a.1.last).unwrap_or(std::cmp::Ordering::Equal));
        let total = users.len();
        let list: Vec<Value> = users
            .into_iter()
            .take(limit)
            .map(|(uid, v)| {
                let mut favs: Vec<&Entry> = v.tracks.iter().filter(|e| e.is_fav()).collect();
                favs.sort_by(|a, b| b.score(now).partial_cmp(&a.score(now)).unwrap_or(std::cmp::Ordering::Equal));
                json!({
                    "id": uid,
                    "login": v.login,
                    "name": if v.name.is_empty() { &v.login } else { &v.name },
                    "tracks": v.tracks.len(),
                    "played": v.tracks.iter().map(|e| e.played).sum::<u32>(),
                    "favorites": favs.len(),
                    "top": favs.iter().take(3).map(|e| e.label()).collect::<Vec<_>>(),
                    "last": v.last,
                })
            })
            .collect();
        drop(d);
        let top: Vec<Value> = self.channel_top(10).into_iter().map(|(e, n)| json!({"video_id": e.video_id, "label": e.label(), "cover": e.cover, "score": n})).collect();
        json!({"total": total, "viewers": list, "top": top})
    }

    pub fn delete(&self, uid: &str) -> bool {
        let gone = self.d.lock().unwrap().users.remove(uid).is_some();
        if gone {
            self.dirty.store(true, Ordering::SeqCst);
        }
        gone
    }
    pub fn clear(&self) {
        self.d.lock().unwrap().users.clear();
        self.dirty.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str, artist: &str, who: &str) -> Track {
        Track { video_id: id.into(), title: format!("Пісня {id}"), artist: artist.into(), requested_by: who.into(), requested_by_id: format!("{who}-id"), source: "request".into(), ..Default::default() }
    }

    #[test]
    fn favourites_after_two_full_plays_or_by_hand() {
        let dir = tempfile::tempdir().unwrap();
        let v = Viewers::load(dir.path());
        let a = t("aaaaaaaaaaa", "Go_A", "olya");
        v.ordered("olya-id", "olya", "Olya", &a);
        assert!(!v.played(&a));
        assert!(v.favorites("olya-id").is_empty());
        assert!(v.played(&a)); // удруге — став улюбленим
        assert_eq!(v.favorites("olya-id").len(), 1);
        // фонова музика не рахується
        let mut bg = t("bbbbbbbbbbb", "KAZKA", "olya");
        bg.source = "fallback".into();
        assert!(!v.played(&bg));
        // вручну
        assert!(v.add_fav("olya-id", "olya", "Olya", &t("ccccccccccc", "KAZKA", "olya")));
        assert!(!v.add_fav("olya-id", "olya", "Olya", &t("ccccccccccc", "KAZKA", "olya")));
        let favs = v.favorites("olya-id");
        assert_eq!(favs.len(), 2);
        assert_eq!(favs[0].video_id, "ccccccccccc"); // ручне улюблене важить більше
        // смак: обидва виконавці відомі
        let ar = v.artists("olya-id");
        assert!(ar.contains_key(&norm("Go_A")) && ar.contains_key(&norm("KAZKA")));
        // збереження й читання
        v.save_if_dirty();
        let v2 = Viewers::load(dir.path());
        assert_eq!(v2.favorites("olya-id").len(), 2);
        assert_eq!(v2.summary(10)["total"], 1);
        assert!(v2.delete("olya-id"));
        assert!(v2.favorites("olya-id").is_empty());
    }

    #[test]
    fn advice_prefers_tracks_close_to_several_favourites() {
        let tr = |id: &str, a: &str| Track { video_id: id.into(), title: id.into(), artist: a.into(), ..Default::default() };
        let r1 = vec![tr("onlyone0001", "X"), tr("common00001", "Y"), tr("heardbefore", "Z")];
        let r2 = vec![tr("other000001", "W"), tr("common00001", "Y")];
        let skip: HashSet<String> = ["heardbefore".to_string()].into();
        let got = rank_radio(&[r1.clone(), r2.clone()], &skip, &HashMap::new());
        assert_eq!(got[0].video_id, "common00001"); // є в радіо обох улюблених
        assert!(!got.iter().any(|t| t.video_id == "heardbefore"));
        // знайомий виконавець піднімає трек
        let fans: HashMap<String, f64> = [(norm("W"), 1.0)].into();
        let got = rank_radio(&[r1, r2], &skip, &fans);
        let pos = |id: &str| got.iter().position(|t| t.video_id == id).unwrap();
        assert!(pos("other000001") < pos("onlyone0001"));
    }

    #[test]
    fn advice_expires_and_is_taken_once() {
        let dir = tempfile::tempdir().unwrap();
        let v = Viewers::load(dir.path());
        v.set_advice("u", t("aaaaaaaaaaa", "Go_A", "u"));
        assert!(v.advised("u").contains("aaaaaaaaaaa"));
        assert_eq!(v.take_advice("u").unwrap().video_id, "aaaaaaaaaaa");
        assert!(v.take_advice("u").is_none());
    }
}
