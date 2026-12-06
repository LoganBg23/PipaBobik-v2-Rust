//! Фонові плейлисти, між якими стрімерка перемикається в застосунку.
//!
//! Зберігаються в data/playlists.json. Який із них грає зараз — google.fallback_playlist у config.toml
//! (порожньо — тиша, коли черга порожня).

use std::path::PathBuf;

use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

pub const LIKED: &str = "LM"; // «Вподобані» у вашому YouTube Music

static ID: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Za-z0-9_-]{2,80}$").unwrap());
static LIST: Lazy<Regex> = Lazy::new(|| Regex::new(r"[?&]list=([A-Za-z0-9_-]+)").unwrap());
static BROWSE: Lazy<Regex> = Lazy::new(|| Regex::new(r"/browse/VL([A-Za-z0-9_-]+)").unwrap());

/// Префікси справжніх ідентифікаторів плейлистів YouTube: PL (звичайні), OLAK (альбоми), RD (мікси),
/// FL (улюблені), UU (завантаження каналу), WL (дивитися пізніше). «LM» (вподобані) — окремо.
const ID_PREFIXES: &[&str] = &["PL", "OLAK", "RD", "FL", "UU", "WL"];

fn looks_like_id(id: &str) -> bool {
    ID.is_match(id) && ID_PREFIXES.iter().any(|p| id.starts_with(p))
}

/// Ідентифікатор плейлиста з посилання YouTube / YouTube Music або сам ідентифікатор.
/// Звичайне слово («hello») ідентифікатором не вважається.
pub fn playlist_id(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if t.eq_ignore_ascii_case(LIKED) {
        return Some(LIKED.into());
    }
    if let Some(c) = LIST.captures(t).or_else(|| BROWSE.captures(t)) {
        let id = &c[1];
        return (id == LIKED || looks_like_id(id)).then(|| id.to_string());
    }
    if t.contains('/') {
        return None;
    }
    let t = match t.strip_prefix("VL") {
        Some(rest) if looks_like_id(rest) => rest,
        _ => t,
    };
    looks_like_id(t).then(|| t.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Playlist {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

pub struct Playlists {
    pub path: PathBuf,
    pub items: Vec<Playlist>,
}

/// Підготовлений до запису вміст `playlists.json` (див. `Playlists::prepare_save`).
pub struct PlaylistsSave {
    path: PathBuf,
    data: String,
}

impl PlaylistsSave {
    /// Атомарний запис (tmp → sync → rename).
    pub fn write(&self) {
        if let Err(e) = crate::fsutil::atomic_write(&self.path, self.data.as_bytes()) {
            tracing::warn!("Не вдалося зберегти плейлисти: {e}");
        }
    }
}

impl Playlists {
    pub fn load(path: PathBuf, active: &str) -> Self {
        let mut items: Vec<Playlist> = match std::fs::read_to_string(&path) {
            Ok(s) => match serde_json::from_str::<Vec<Playlist>>(&s) {
                Ok(v) => v,
                Err(e) => {
                    // пошкоджений файл не губимо мовчки: копія .bad лишається, поки наступний запис його замінить
                    let saved = crate::fsutil::quarantine(&path);
                    tracing::error!("{} пошкоджений ({e}); {}", path.display(), if saved { "копію збережено як .bad" } else { "копію зберегти не вдалося" });
                    Vec::new()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                tracing::error!("Не вдалося прочитати {}: {e}", path.display());
                crate::fsutil::quarantine(&path);
                Vec::new()
            }
        };
        items = items
            .into_iter()
            .filter(|p| !p.id.is_empty())
            .map(|mut p| {
                if p.name.is_empty() {
                    p.name = p.id.clone();
                }
                p
            })
            .collect();
        let first = items.is_empty();
        if first {
            // перший запуск: «Вподобані» і плейлист, який уже був у config.toml
            items.push(Playlist { id: LIKED.into(), name: "Вподобані".into() });
            if let Some(pid) = playlist_id(active).filter(|p| p != LIKED) {
                items.push(Playlist { id: pid, name: "Мій плейлист".into() });
            }
        }
        let me = Self { path, items };
        if first {
            me.save();
        }
        me
    }

    pub fn save(&self) {
        self.prepare_save().write();
    }

    /// Знімок для запису. Робиться під локом (швидко), а `write()` — уже без нього: файловий ввід-вивід
    /// не має блокувати `std::sync::Mutex` в async-коді.
    pub fn prepare_save(&self) -> PlaylistsSave {
        PlaylistsSave { path: self.path.clone(), data: serde_json::to_string_pretty(&self.items).unwrap_or_default() }
    }

    pub fn get(&self, id: &str) -> Option<&Playlist> {
        self.items.iter().find(|p| p.id == id)
    }

    /// Додає плейлист. Наявний не перейменовується (назву, яку дала стрімерка, не затираємо): `name` лише
    /// заповнює порожню назву. Для зміни назви є `rename`.
    pub fn add(&mut self, id: &str, name: &str) {
        if let Some(p) = self.items.iter_mut().find(|p| p.id == id) {
            if p.name.is_empty() && !name.is_empty() {
                p.name = name.into();
            } else {
                return; // нічого не змінилось — файл не чіпаємо
            }
        } else {
            self.items.push(Playlist { id: id.into(), name: if name.is_empty() { "Плейлист".into() } else { name.into() } });
        }
        self.save();
    }

    pub fn rename(&mut self, id: &str, name: &str) -> bool {
        match self.items.iter_mut().find(|p| p.id == id) {
            Some(p) if !name.is_empty() => {
                p.name = name.into();
                self.save();
                true
            }
            _ => false,
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.items.retain(|p| p.id != id);
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(playlist_id("https://music.youtube.com/playlist?list=PLabc_123").as_deref(), Some("PLabc_123"));
        assert_eq!(playlist_id("https://music.youtube.com/browse/VLPLxyz").as_deref(), Some("PLxyz"));
        assert_eq!(playlist_id("lm").as_deref(), Some("LM"));
        assert_eq!(playlist_id("VLPLqq").as_deref(), Some("PLqq"));
        assert_eq!(playlist_id("https://example.com/a"), None);
        assert_eq!(playlist_id(""), None);
    }

    #[test]
    fn plain_words_are_not_ids() {
        assert_eq!(playlist_id("hello"), None);
        assert_eq!(playlist_id("music"), None);
        assert_eq!(playlist_id("https://music.youtube.com/playlist?list=hello"), None);
        assert_eq!(playlist_id("OLAK5uy_abc").as_deref(), Some("OLAK5uy_abc"));
        assert_eq!(playlist_id("RDCLAK5uy_xyz").as_deref(), Some("RDCLAK5uy_xyz"));
    }

    #[test]
    fn add_keeps_existing_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Playlists::load(dir.path().join("playlists.json"), "");
        p.add("PLx1", "Моя");
        p.add("PLx1", "Мій плейлист");
        assert_eq!(p.get("PLx1").unwrap().name, "Моя");
        assert!(p.rename("PLx1", "Інша"));
        assert_eq!(p.get("PLx1").unwrap().name, "Інша");
    }

    #[test]
    fn corrupt_file_is_quarantined() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        std::fs::write(&path, "{broken").unwrap();
        let p = Playlists::load(path.clone(), "");
        assert_eq!(p.items.len(), 1); // «Вподобані»
        assert_eq!(std::fs::read_to_string(dir.path().join("playlists.json.bad")).unwrap(), "{broken");
    }

    #[test]
    fn first_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Playlists::load(dir.path().join("playlists.json"), "PLmine");
        assert_eq!(p.items.len(), 2);
        p.add("PLnew", "");
        p.rename("PLnew", "Нове");
        let p2 = Playlists::load(dir.path().join("playlists.json"), "");
        assert_eq!(p2.get("PLnew").unwrap().name, "Нове");
    }
}
