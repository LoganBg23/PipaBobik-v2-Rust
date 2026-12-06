//! Тести, що мають падати через знахідки з docs/BUGS.md (локальний HTTP-сервер).
//! Код проєкту не виправлено: тест зелений лише після виправлення.

use std::sync::Once;

use pipabobik_core::app::{Bot, BotOptions};
use pipabobik_core::config::load_config;
use serde_json::{json, Value};

const CONFIGURED: &str = "[twitch]\nchannel = \"pipa\"\nclient_id = \"abcdefghijklmnop\"\nclient_secret = \"s\"\n\n[google]\ncookies_from_browser = \"\"\nfallback_playlist = \"\"\n";

static ROOT: Once = Once::new();

struct T {
    base: String,
    key: String,
    http: reqwest::Client,
    cfg_path: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl T {
    async fn new() -> T {
        // ROOT у ядрі обчислюється один раз на процес, тож усі тести цього файлу ділять одну теку data/
        ROOT.call_once(|| {
            let d = tempfile::tempdir().unwrap();
            std::env::set_var("PIPABOBIK_ROOT", d.path());
            std::mem::forget(d);
        });
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        std::fs::write(&cfg_path, CONFIGURED).unwrap();
        let cfg = load_config(&cfg_path).unwrap();
        let bot = Bot::new(cfg, BotOptions::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let key = bot.key.clone();
        let app = pipabobik_core::server::router(bot);
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        T { base, key, http: reqwest::Client::new(), cfg_path, _dir: dir }
    }
}

/// B-03: головний ключ віддається на `GET /` без автентифікації й без перевірки Host (DNS rebinding).
#[tokio::test(flavor = "multi_thread")]
async fn b03_index_does_not_leak_key_to_foreign_host() {
    let t = T::new().await;
    let r = t.http.get(format!("{}/", t.base)).header("Host", "evil.example:17777").send().await.unwrap();
    let status = r.status().as_u16();
    let body = r.text().await.unwrap_or_default();
    assert!(status >= 400 || !body.contains(&t.key), "ключ панелі віддано на запит із чужим Host (статус {status})");
}

/// B-11: збій запису config.toml не доходить до користувача: API все одно відповідає `{"ok": true}`.
#[tokio::test(flavor = "multi_thread")]
async fn b11_settings_save_failure_is_reported() {
    let t = T::new().await;
    // робимо запис неможливим: на місці файлу — тека
    std::fs::remove_file(&t.cfg_path).unwrap();
    std::fs::create_dir(&t.cfg_path).unwrap();
    let r = t.http.post(format!("{}/api/settings", t.base)).header("X-Pipabobik-Key", &t.key).json(&json!({"rules": {"cooldown": 45}})).send().await.unwrap();
    let status = r.status().as_u16();
    let body: Value = r.json().await.unwrap_or(Value::Null);
    assert!(status >= 400 || body["ok"] != json!(true), "збереження не вдалося, а відповідь: {status} {body}");
}

/// M-45: сторінки віддаються без захисних заголовків (X-Frame-Options / CSP).
#[tokio::test(flavor = "multi_thread")]
async fn m45_pages_have_frame_protection_headers() {
    let t = T::new().await;
    let r = t.http.get(format!("{}/widget", t.base)).send().await.unwrap();
    let h = r.headers();
    assert!(h.contains_key("x-frame-options") || h.contains_key("content-security-policy"), "немає ні X-Frame-Options, ні CSP: {h:?}");
}

/// M-46: `/api/state` відкритий без ключа з `Access-Control-Allow-Origin: *` (будь-який сайт читає чергу, акаунт бота, помилки).
#[tokio::test(flavor = "multi_thread")]
async fn m46_state_is_not_readable_cross_origin() {
    let t = T::new().await;
    let r = t.http.get(format!("{}/api/state", t.base)).send().await.unwrap();
    let acao = r.headers().get("access-control-allow-origin").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    assert_ne!(acao, "*", "/api/state без ключа дозволяє читання з будь-якого сайту");
}
