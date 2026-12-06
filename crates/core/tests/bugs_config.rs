//! Тести, що мають падати через знахідки з docs/BUGS.md (config.toml, файли даних).
//! Код проєкту не виправлено: тест зелений лише після виправлення.

use pipabobik_core::config::{load_config, set_values};
use pipabobik_core::playlists::{playlist_id, Playlists};
use serde_json::{json, Map, Value};

fn backup_exists(dir: &std::path::Path, original: &str) -> bool {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .any(|n| n != original && (n.contains("bak") || n.contains("bad") || n.contains("corrupt")))
}

/// B-02: файл не прочитався як UTF-8 (cp1251) → `unwrap_or_default()` → config.toml перезаписується майже порожнім.
#[test]
fn b02_set_values_does_not_wipe_unreadable_config() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let mut bytes = b"[twitch]\nchannel = \"pipa\"\nclient_secret = \"s3cret\"\n# ".to_vec();
    bytes.extend_from_slice(&[0xE2, 0xFF, 0xFE, b'\n']); // не UTF-8
    std::fs::write(&path, &bytes).unwrap();

    let _ = set_values(&path, &[("rules", json!({"cooldown": 45}))]);

    let after = std::fs::read(&path).unwrap();
    let after = String::from_utf8_lossy(&after);
    assert!(after.contains("channel") && after.contains("s3cret"), "налаштування не мають зникати, коли файл не вдалося прочитати. Тепер у файлі: {after:?}");
}

/// B-13: одночасні збереження: read-modify-write без блокування і спільний `config.toml.tmp` губить оновлення.
#[test]
fn b13_concurrent_set_values_keeps_every_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[rules]\n").unwrap();

    const THREADS: usize = 8;
    const ROUNDS: usize = 25;
    std::thread::scope(|s| {
        for t in 0..THREADS {
            let path = path.clone();
            s.spawn(move || {
                for r in 0..ROUNDS {
                    let mut m = Map::new();
                    m.insert(format!("k_{t}_{r}"), json!(1));
                    let _ = set_values(&path, &[("rules", Value::Object(m))]);
                }
            });
        }
    });

    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let missing = (0..THREADS).flat_map(|t| (0..ROUNDS).map(move |r| format!("k_{t}_{r}"))).filter(|k| !text.contains(k.as_str())).count();
    assert_eq!(missing, 0, "після {THREADS}×{ROUNDS} паралельних збережень у файлі бракує {missing} ключів");
}

/// M-35: заміна значення стирає коментар у кінці рядка.
#[test]
fn m35_set_values_keeps_trailing_comment() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[rules]\ncooldown = 30 # секунд між замовленнями\n").unwrap();
    set_values(&path, &[("rules", json!({"cooldown": 45}))]).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("cooldown = 45"), "{text}");
    assert!(text.contains("# секунд між замовленнями"), "коментар у кінці рядка зник: {text}");
}

/// M-52: помилка розбору TOML цитує рядок із `client_secret` і потрапляє в журнал.
#[test]
fn m52_config_parse_error_does_not_echo_secret() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[twitch]\nclient_secret = \"TOPSECRET123\"x\n").unwrap();
    let err = load_config(&path).err().expect("зламаний TOML має давати помилку").to_string();
    assert!(!err.contains("TOPSECRET123"), "текст помилки містить секрет: {err}");
}

/// B-12 (playlists.json): пошкоджений файл читається як порожній і одразу перезаписується значеннями за замовчуванням.
#[test]
fn b12_corrupt_playlists_file_is_not_silently_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("playlists.json");
    std::fs::write(&path, "{broken").unwrap();
    let _ = Playlists::load(path.clone(), "LM");
    let now = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(now == "{broken" || backup_exists(dir.path(), "playlists.json"), "список плейлистів перезаписано без резервної копії: {now:?}");
}

/// M-22: будь-яке слово з 2-80 символів приймається як ідентифікатор плейлиста.
#[test]
fn m22_playlist_id_rejects_plain_words() {
    assert_eq!(playlist_id("hello"), None, "«hello» не схоже на ідентифікатор плейлиста YouTube");
}

/// M-22: повторне `add` перейменовує вже наявний плейлист (майстер викликає його з назвою «Мій плейлист»).
#[test]
fn m22_playlists_add_does_not_rename_existing() {
    let dir = tempfile::tempdir().unwrap();
    let mut pl = Playlists::load(dir.path().join("playlists.json"), "");
    pl.add("PLtest123", "Моя назва");
    pl.add("PLtest123", "Мій плейлист");
    assert_eq!(pl.get("PLtest123").unwrap().name, "Моя назва");
}
