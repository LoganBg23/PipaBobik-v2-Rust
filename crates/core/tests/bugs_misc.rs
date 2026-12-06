//! Тести, що мають падати через знахідки з docs/BUGS.md (оновлення, журнал помилок, OAuth).
//! Код проєкту не виправлено: тест зелений лише після виправлення.

use pipabobik_core::errors::source_name;
use pipabobik_core::twitch::TwitchAuth;
use pipabobik_core::updater::{archive_path, archive_ready};

fn state_of(url: &str) -> String {
    url.split(['?', '&']).find_map(|p| p.strip_prefix("state=")).unwrap_or("").to_string()
}

/// B-04: «архів готовий», якщо файл непорожній і розмір збігається; вміст (ZIP, хеш) не перевіряється.
#[test]
fn b04_archive_ready_rejects_non_zip_content() {
    let root = tempfile::tempdir().unwrap();
    let path = archive_path(root.path(), "v2.0.99");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let garbage = b"not a zip!";
    std::fs::write(&path, garbage).unwrap();
    assert!(!archive_ready(root.path(), "v2.0.99", garbage.len() as u64), "сміття з правильним розміром не може бути «готовим архівом»");
    assert!(!archive_ready(root.path(), "v2.0.99", 0), "при невідомому розмірі підходить будь-який непорожній файл");
}

/// M-41: у `SOURCES` ключ `winproc`, а модулів `proc` і `system` там немає: їхні помилки підписані як «Бот».
#[test]
fn m41_error_source_knows_proc_and_system_modules() {
    assert_ne!(source_name("pipabobik_core::proc"), "Бот");
    assert_ne!(source_name("pipabobik_core::system"), "Бот");
}

/// M-49: OAuth `state` один на процес, не одноразовий: два виклики `/auth` дають однаковий `state`.
#[test]
fn m49_authorize_url_uses_fresh_state_every_time() {
    let dir = tempfile::tempdir().unwrap();
    let auth = TwitchAuth::new("cid", "secret", dir.path().join("token.json"), "http://localhost:17777/auth/callback".into(), reqwest::Client::new());
    let a = state_of(&auth.authorize_url());
    let b = state_of(&auth.authorize_url());
    assert!(!a.is_empty());
    assert_ne!(a, b, "state має бути новим на кожну спробу входу");
}
