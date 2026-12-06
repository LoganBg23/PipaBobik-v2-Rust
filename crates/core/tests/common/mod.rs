//! Спільні підробки для тестів знахідок з docs/BUGS.md.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use pipabobik_core::config::Config;
use pipabobik_core::jukebox::{BoxFut, Jukebox, Playback, Source, Stream};
use pipabobik_core::music::MusicError;
use pipabobik_core::player::Outcome;
use pipabobik_core::track::Track;

/// Джерело, що нічого не знає й нікуди не ходить.
pub struct NullSource;

impl Source for NullSource {
    fn resolve_stream<'a>(&'a self, t: &'a Track) -> BoxFut<'a, Option<Stream>> {
        Box::pin(async move { Some((format!("http://{}", t.video_id), HashMap::new(), 0)) })
    }
    fn playlist<'a>(&'a self, _pl: &'a str, _s: bool) -> BoxFut<'a, Vec<Track>> {
        Box::pin(async { Vec::new() })
    }
    fn rate<'a>(&'a self, _v: &'a str, _l: bool) -> BoxFut<'a, Result<(), MusicError>> {
        Box::pin(async { Ok(()) })
    }
}

/// Програвач, що ніколи не грає.
pub struct NullPlayer;

impl Playback for NullPlayer {
    fn play<'a>(&'a self, _url: &'a str, _h: &'a HashMap<String, String>, _start: f64) -> BoxFut<'a, Outcome> {
        Box::pin(async { Outcome::Ended })
    }
    fn stop(&self) -> BoxFut<'_, ()> {
        Box::pin(async {})
    }
    fn position(&self) -> f64 {
        0.0
    }
    fn paused(&self) -> bool {
        false
    }
    fn volume(&self) -> i64 {
        50
    }
    fn set_volume(&self, _v: i64) -> BoxFut<'_, ()> {
        Box::pin(async {})
    }
    fn seek(&self, _p: f64) -> BoxFut<'_, bool> {
        Box::pin(async { true })
    }
    fn set_pause(&self, _p: bool) -> BoxFut<'_, ()> {
        Box::pin(async {})
    }
    fn last_played(&self) -> f64 {
        0.0
    }
    fn last_error(&self) -> String {
        String::new()
    }
}

/// Джукбокс на підробках, з даними у власній тимчасовій папці. Тека живе, поки живе повернутий `TempDir`.
pub fn jukebox_with(cfg: Config) -> (Arc<Jukebox>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let jb = Jukebox::new(Arc::new(RwLock::new(cfg)), Arc::new(NullSource), Arc::new(NullPlayer), dir.path().to_path_buf());
    (jb, dir)
}

pub fn jukebox() -> (Arc<Jukebox>, tempfile::TempDir) {
    let mut cfg = Config::default();
    cfg.set("google", "fallback_playlist", serde_json::json!(""));
    jukebox_with(cfg)
}

pub fn track(id: &str, title: &str, artist: &str, duration: u64) -> Track {
    Track { video_id: id.into(), title: title.into(), artist: artist.into(), duration, ..Default::default() }
}
