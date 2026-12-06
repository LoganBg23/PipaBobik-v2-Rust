//! Twitch: OAuth (authorization code + refresh), Helix API, чат через EventSub WebSocket.
//!
//! Офіційний сучасний шлях Twitch:
//!   * читання чату — EventSub `channel.chat.message` по WebSocket;
//!   * надсилання — Helix `POST /chat/messages`.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::{FutureExt, SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{watch, Mutex, RwLock};
use tokio_tungstenite::tungstenite::Message;

pub const AUTH_URL: &str = "https://id.twitch.tv/oauth2/authorize";
pub const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
pub const VALIDATE_URL: &str = "https://id.twitch.tv/oauth2/validate";
pub const HELIX: &str = "https://api.twitch.tv/helix";
pub const EVENTSUB_WS: &str = "wss://eventsub.wss.twitch.tv/ws?keepalive_timeout_seconds=30";
pub const SCOPES: &[&str] = &["user:read:chat", "user:write:chat", "user:bot"];

/// Скільки живе `state` входу (одноразовий, див. M-49).
const STATE_TTL: Duration = Duration::from_secs(600);
/// Скільки незавершених входів пам'ятаємо одночасно.
const STATE_MAX: usize = 16;

#[derive(Debug, Clone, Default)]
pub struct ChatMessage {
    pub message_id: String,
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub text: String,
    pub badges: HashSet<String>,
    /// Логін (нижнім регістром) автора повідомлення, на яке це відповідь; порожньо, якщо це не reply.
    pub reply_parent_login: String,
}

/// Невидимі символи й символи форматування, що ламають розбір команд (B-07): пробіли, керівні,
/// нульової ширини, напрямку тексту, «теги» U+E0000 (їх 7TV/Chatterino додають до повторного
/// повідомлення, щоб обійти фільтр дублікатів).
pub fn is_invisible(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(c,
            '\u{00AD}' | '\u{034F}' | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}')
}

/// `trim`, що на початку й у кінці знімає ще й невидимі символи.
pub fn trim_invisible(s: &str) -> &str {
    s.trim_matches(is_invisible)
}

/// Прибирає на початку тексту «@нік» відповіді (нік — логін або відображуване ім'я автора батьківського
/// повідомлення). Порівнює цілий перший токен без урахування регістру, а не байтові зрізи (B-01).
fn strip_reply_prefix<'a>(text: &'a str, names: &[&str]) -> &'a str {
    let Some(rest) = text.strip_prefix('@') else { return text };
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let token = rest[..end].to_lowercase();
    if !token.is_empty() && names.iter().any(|n| !n.is_empty() && n.to_lowercase() == token) {
        &rest[end..]
    } else {
        text
    }
}

impl ChatMessage {
    pub fn is_broadcaster(&self) -> bool {
        self.badges.contains("broadcaster")
    }
    pub fn is_mod(&self) -> bool {
        ["broadcaster", "moderator", "lead_moderator"].iter().any(|b| self.badges.contains(*b))
    }
    pub fn is_vip(&self) -> bool {
        self.badges.contains("vip")
    }
    pub fn is_sub(&self) -> bool {
        self.badges.contains("subscriber") || self.badges.contains("founder")
    }

    pub fn from_event(ev: &Value) -> Self {
        let raw = trim_invisible(ev["message"]["text"].as_str().unwrap_or(""));
        let parent_login = ev["reply"]["parent_user_login"].as_str().unwrap_or("");
        let parent_name = ev["reply"]["parent_user_name"].as_str().unwrap_or("");
        // якщо це відповідь на повідомлення, Twitch додає на початок "@нік "
        let text = strip_reply_prefix(raw, &[parent_login, parent_name]);
        let login = ev["chatter_user_login"].as_str().unwrap_or("").to_string();
        Self {
            message_id: ev["message_id"].as_str().unwrap_or("").into(),
            user_id: ev["chatter_user_id"].as_str().unwrap_or("").into(),
            display_name: ev["chatter_user_name"].as_str().filter(|s| !s.is_empty()).unwrap_or(&login).into(),
            login,
            text: trim_invisible(text).into(),
            badges: ev["badges"].as_array().map(|a| a.iter().filter_map(|b| b["set_id"].as_str().map(String::from)).collect()).unwrap_or_default(),
            reply_parent_login: parent_login.to_lowercase(),
        }
    }
}

#[derive(Debug)]
pub enum TwitchError {
    Auth(String),
    Net(String),
}

impl std::fmt::Display for TwitchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TwitchError::Auth(s) | TwitchError::Net(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for TwitchError {}

impl From<reqwest::Error> for TwitchError {
    fn from(e: reqwest::Error) -> Self {
        TwitchError::Net(e.to_string())
    }
}

#[derive(Default, Clone)]
struct Tokens {
    access: Option<String>,
    refresh: Option<String>,
    user_id: Option<String>,
    login: Option<String>,
}

/// Порівняння рядків за сталий час (для `state`).
fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn random_state() -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    (0..32).map(|_| A[rand::random_range(0..A.len())] as char).collect()
}

/// Зберігає та оновлює токен користувача (акаунта бота).
pub struct TwitchAuth {
    pub client_id: String,
    client_secret: String,
    token_path: PathBuf,
    pub redirect_uri: String,
    tokens: std::sync::RwLock<Tokens>,
    /// Видані, але ще не використані `state` входу (одноразові, з терміном дії).
    states: std::sync::Mutex<Vec<(String, Instant)>>,
    refresh_lock: Mutex<()>,
    authorized: watch::Sender<bool>,
    /// Остання перевірка/оновлення токена не вдалася через мережу чи збій Twitch — варто повторити.
    transient: AtomicBool,
    http: reqwest::Client,
}

impl TwitchAuth {
    pub fn new(client_id: &str, client_secret: &str, token_path: PathBuf, redirect_uri: String, http: reqwest::Client) -> Self {
        let mut t = Tokens::default();
        match std::fs::read_to_string(&token_path) {
            Ok(s) => match serde_json::from_str::<Value>(&s) {
                Ok(d) => {
                    t.access = d["access_token"].as_str().map(String::from);
                    t.refresh = d["refresh_token"].as_str().map(String::from);
                }
                Err(_) => Self::quarantine_token(&token_path),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => Self::quarantine_token(&token_path),
        }
        Self {
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            token_path,
            redirect_uri,
            tokens: std::sync::RwLock::new(t),
            states: std::sync::Mutex::new(Vec::new()),
            refresh_lock: Mutex::new(()),
            authorized: watch::channel(false).0,
            transient: AtomicBool::new(false),
            http,
        }
    }

    /// Файл токена пошкоджений (обрізаний чи нечитабельний): лишаємо копію `.bad` і просимо увійти знову.
    fn quarantine_token(path: &std::path::Path) {
        if crate::fsutil::quarantine(path) {
            tracing::warn!("Файл {} пошкоджено — копію збережено як .bad; потрібен повторний вхід в Twitch", path.display());
        } else {
            tracing::warn!("Не вдалося прочитати {}; потрібен повторний вхід в Twitch", path.display());
        }
    }

    pub fn is_authorized(&self) -> bool {
        *self.authorized.borrow()
    }
    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.authorized.subscribe()
    }
    fn set_authorized(&self, v: bool) {
        self.authorized.send_replace(v);
    }
    /// Остання невдача була тимчасовою (мережа, 5xx, 429) — авторизацію варто перевірити ще раз згодом.
    pub fn needs_retry(&self) -> bool {
        self.transient.load(Ordering::Relaxed)
    }
    pub fn login(&self) -> Option<String> {
        self.tokens.read().unwrap().login.clone()
    }
    pub fn user_id(&self) -> Option<String> {
        self.tokens.read().unwrap().user_id.clone()
    }
    pub fn access_token(&self) -> Option<String> {
        self.tokens.read().unwrap().access.clone()
    }
    pub fn has_refresh(&self) -> bool {
        self.tokens.read().unwrap().refresh.is_some()
    }

    fn save(&self) {
        let t = self.tokens.read().unwrap().clone();
        let data = json!({"access_token": t.access, "refresh_token": t.refresh}).to_string();
        if let Err(e) = crate::fsutil::atomic_write(&self.token_path, data.as_bytes()) {
            tracing::error!("Не вдалося зберегти {}: {e}", self.token_path.display());
        }
    }

    /// Адреса входу з НОВИМ одноразовим `state` (діє 10 хвилин).
    pub fn authorize_url(&self) -> String {
        let state = random_state();
        {
            let mut st = self.states.lock().unwrap();
            let now = Instant::now();
            st.retain(|(_, at)| now.duration_since(*at) < STATE_TTL);
            if st.len() >= STATE_MAX {
                st.remove(0);
            }
            st.push((state.clone(), now));
        }
        let q = [
            ("response_type", "code"),
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("scope", &SCOPES.join(" ")),
            ("state", state.as_str()),
            ("force_verify", "true"), // дозволяє обрати інший акаунт (бота)
        ];
        let qs: Vec<String> = q.iter().map(|(k, v)| format!("{k}={}", urlencoding::encode(v))).collect();
        format!("{AUTH_URL}?{}", qs.join("&"))
    }

    /// Перевіряє `state` і одразу «спалює» його: повторно той самий не спрацює.
    fn take_state(&self, given: &str) -> bool {
        let mut st = self.states.lock().unwrap();
        let now = Instant::now();
        st.retain(|(_, at)| now.duration_since(*at) < STATE_TTL);
        let mut found = None;
        for (i, (s, _)) in st.iter().enumerate() {
            if ct_eq(s, given) {
                found = Some(i);
            }
        }
        match found {
            Some(i) => {
                st.remove(i);
                true
            }
            None => false,
        }
    }

    /// Помилка 5xx/429 — тимчасова (`Net`), решта (400/401…) — відмова (`Auth`).
    async fn token_request(&self, form: &[(&str, &str)]) -> Result<Value, TwitchError> {
        let r = self.http.post(TOKEN_URL).form(form).timeout(Duration::from_secs(20)).send().await?;
        let status = r.status();
        let body: Value = r.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let msg = body["message"].as_str().map(String::from).unwrap_or_else(|| body.to_string());
            return Err(if status.is_server_error() || status.as_u16() == 429 { TwitchError::Net(format!("{status}: {msg}")) } else { TwitchError::Auth(msg) });
        }
        Ok(body)
    }

    pub async fn exchange_code(&self, code: &str, state: &str) -> Result<(), TwitchError> {
        if !self.take_state(state) {
            return Err(TwitchError::Auth("Невірний або застарілий state — спробуйте авторизуватися ще раз".into()));
        }
        let body = self
            .token_request(&[
                ("client_id", &self.client_id),
                ("client_secret", &self.client_secret),
                ("code", code),
                ("grant_type", "authorization_code"),
                ("redirect_uri", &self.redirect_uri),
            ])
            .await
            .map_err(|e| TwitchError::Auth(format!("Twitch відмовив: {e}")))?;
        {
            let mut t = self.tokens.write().unwrap();
            t.access = body["access_token"].as_str().map(String::from);
            t.refresh = body["refresh_token"].as_str().map(String::from);
        }
        self.save();
        if !self.validate().await {
            return Err(TwitchError::Auth(if self.needs_retry() {
                "Токен отримано, але Twitch зараз не дав його перевірити — спробуйте ще раз за хвилину".into()
            } else {
                "Токен отримано, але він не пройшов перевірку (можливо, не вистачає прав) — авторизуйтесь ще раз".into()
            }));
        }
        Ok(())
    }

    pub async fn refresh(&self) -> Result<(), TwitchError> {
        let _g = self.refresh_lock.lock().await;
        let refresh = self.tokens.read().unwrap().refresh.clone();
        let Some(refresh) = refresh else {
            return Err(TwitchError::Auth("Немає refresh-токена — потрібна повторна авторизація".into()));
        };
        let body = match self
            .token_request(&[
                ("client_id", &self.client_id),
                ("client_secret", &self.client_secret),
                ("grant_type", "refresh_token"),
                ("refresh_token", &refresh),
            ])
            .await
        {
            Ok(b) => b,
            Err(TwitchError::Net(e)) => {
                // мережа чи збій Twitch: авторизацію НЕ скидаємо, повторимо пізніше (B-05)
                self.transient.store(true, Ordering::Relaxed);
                return Err(TwitchError::Net(format!("Не вдалося оновити токен (тимчасово): {e}")));
            }
            Err(e) => {
                self.set_authorized(false);
                return Err(TwitchError::Auth(format!("Не вдалося оновити токен: {e}")));
            }
        };
        {
            let mut t = self.tokens.write().unwrap();
            t.access = body["access_token"].as_str().map(String::from);
            if let Some(r) = body["refresh_token"].as_str() {
                t.refresh = Some(r.into());
            }
        }
        self.save();
        tracing::info!("Токен Twitch оновлено");
        Ok(())
    }

    /// Перевіряє токен (Twitch вимагає робити це щогодини). Оновлює за потреби.
    /// Недійсним токен вважається лише за відповіді 401; мережа й 5xx стан не змінюють (B-05).
    pub async fn validate(&self) -> bool {
        for attempt in 0..2 {
            let Some(tok) = self.access_token() else { break };
            let r = self.http.get(VALIDATE_URL).header("Authorization", format!("OAuth {tok}")).timeout(Duration::from_secs(15)).send().await;
            match r {
                Ok(r) if r.status().is_success() => {
                    let d: Value = r.json().await.unwrap_or(Value::Null);
                    let scopes: HashSet<&str> = d["scopes"].as_array().map(|a| a.iter().filter_map(|s| s.as_str()).collect()).unwrap_or_default();
                    let missing: Vec<&str> = SCOPES[..2].iter().copied().filter(|s| !scopes.contains(s)).collect();
                    if !missing.is_empty() {
                        tracing::error!("У токена бракує прав {missing:?} — авторизуйтесь ще раз");
                        self.transient.store(false, Ordering::Relaxed);
                        return false;
                    }
                    {
                        let mut t = self.tokens.write().unwrap();
                        t.user_id = d["user_id"].as_str().map(String::from);
                        t.login = d["login"].as_str().map(String::from);
                    }
                    self.transient.store(false, Ordering::Relaxed);
                    self.set_authorized(true);
                    return true;
                }
                Ok(r) if r.status().as_u16() == 401 => {}
                Ok(r) => {
                    tracing::warn!("validate: Twitch відповів {} — спробую пізніше", r.status());
                    self.transient.store(true, Ordering::Relaxed);
                    return self.is_authorized();
                }
                Err(e) => {
                    tracing::warn!("validate: {e}");
                    self.transient.store(true, Ordering::Relaxed);
                    return self.is_authorized();
                }
            }
            if attempt == 0 && self.has_refresh() {
                match self.refresh().await {
                    Ok(()) => continue,
                    Err(TwitchError::Net(e)) => {
                        tracing::warn!("{e}");
                        return self.is_authorized();
                    }
                    Err(e) => tracing::error!("{e}"),
                }
            }
            break;
        }
        self.transient.store(false, Ordering::Relaxed);
        self.set_authorized(false);
        false
    }
}

pub struct Helix {
    pub auth: Arc<TwitchAuth>,
    http: reqwest::Client,
}

impl Helix {
    pub fn new(auth: Arc<TwitchAuth>, http: reqwest::Client) -> Self {
        Self { auth, http }
    }

    pub async fn request(&self, method: reqwest::Method, path: &str, query: &[(&str, &str)], body: Option<&Value>) -> Result<(u16, Value), TwitchError> {
        let mut refreshed = false;
        for _ in 0..4 {
            let tok = self.auth.access_token().unwrap_or_default();
            let mut rb = self
                .http
                .request(method.clone(), format!("{HELIX}{path}"))
                .query(query)
                .header("Authorization", format!("Bearer {tok}"))
                .header("Client-Id", &self.auth.client_id)
                .timeout(Duration::from_secs(20));
            if let Some(b) = body {
                rb = rb.json(b);
            }
            let r = rb.send().await?;
            let status = r.status().as_u16();
            // токен міг прострочитись і між повторами після 429, тож оновлюємо раз за запит, а не лише на першій спробі
            if status == 401 && !refreshed {
                refreshed = true;
                self.auth.refresh().await?;
                continue;
            }
            if status == 429 {
                let reset: f64 = r.headers().get("Ratelimit-Reset").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let wait = (reset - crate::track::now_secs()).max(0.5);
                tokio::time::sleep(Duration::from_secs_f64(wait.min(30.0))).await;
                continue;
            }
            let data: Value = r.json().await.unwrap_or(json!({}));
            return Ok((status, data));
        }
        Ok((0, json!({})))
    }

    pub async fn get_user_id(&self, login: &str) -> Result<Option<String>, TwitchError> {
        let (status, d) = self.request(reqwest::Method::GET, "/users", &[("login", login)], None).await?;
        Ok((status == 200).then(|| d["data"][0]["id"].as_str().map(String::from)).flatten())
    }

    pub async fn send_chat(&self, broadcaster_id: &str, text: &str, reply_to: Option<&str>) -> Result<bool, TwitchError> {
        let text: String = text.chars().take(500).collect();
        let mut body = json!({"broadcaster_id": broadcaster_id, "sender_id": self.auth.user_id(), "message": text});
        if let Some(r) = reply_to.filter(|r| !r.is_empty()) {
            body["reply_parent_message_id"] = json!(r);
        }
        let (status, d) = self.request(reqwest::Method::POST, "/chat/messages", &[], Some(&body)).await?;
        let ok = status == 200 && d["data"][0]["is_sent"].as_bool().unwrap_or(false);
        if !ok {
            tracing::warn!("Повідомлення не надіслано ({status}): {d}");
        }
        Ok(ok)
    }

    /// Підписки на чат цього каналу: (id, session_id).
    async fn chat_subscriptions(&self, broadcaster_id: &str) -> Vec<(String, String)> {
        let Ok((200, d)) = self.request(reqwest::Method::GET, "/eventsub/subscriptions", &[("type", "channel.chat.message")], None).await else {
            return vec![];
        };
        d["data"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|s| s["condition"]["broadcaster_user_id"].as_str() == Some(broadcaster_id))
                    .filter_map(|s| Some((s["id"].as_str()?.to_string(), s["transport"]["session_id"].as_str().unwrap_or("").to_string())))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub async fn subscribe_chat(&self, session_id: &str, broadcaster_id: &str) -> Result<(), TwitchError> {
        let body = json!({
            "type": "channel.chat.message",
            "version": "1",
            "condition": {"broadcaster_user_id": broadcaster_id, "user_id": self.auth.user_id()},
            "transport": {"method": "websocket", "session_id": session_id},
        });
        let (mut status, mut d) = self.request(reqwest::Method::POST, "/eventsub/subscriptions", &[], Some(&body)).await?;
        if status == 409 {
            // «така підписка вже є» — але вона може належати старій сесії, що вже мертва (M-33).
            // Перевіряємо; якщо підписка не на нашій сесії — прибираємо застарілі й створюємо заново.
            let subs = self.chat_subscriptions(broadcaster_id).await;
            if subs.is_empty() || subs.iter().any(|(_, sid)| sid == session_id) {
                return Ok(());
            }
            tracing::warn!("Підписка на чат прив'язана до іншої сесії — видаляю й створюю заново");
            for (id, _) in &subs {
                let _ = self.request(reqwest::Method::DELETE, "/eventsub/subscriptions", &[("id", id.as_str())], None).await;
            }
            (status, d) = self.request(reqwest::Method::POST, "/eventsub/subscriptions", &[], Some(&body)).await?;
            if status == 409 {
                tracing::warn!("Підписка на чат: після очищення Twitch усе ще відповідає 409");
                return Ok(());
            }
        }
        if status != 202 {
            let msg = d["message"].as_str().map(String::from).unwrap_or_else(|| d.to_string());
            let text = format!("Не вдалося підписатися на чат ({status}): {msg}");
            // 5xx і вичерпані повтори (0) — збій Twitch, а не відмова доступу
            return Err(if status >= 500 || status == 0 { TwitchError::Net(text) } else { TwitchError::Auth(text) });
        }
        Ok(())
    }
}

pub type Handler = Arc<dyn Fn(ChatMessage) + Send + Sync>;

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Останні `message_id` сповіщень EventSub: Twitch може надіслати те саме двічі (M-31).
#[derive(Default)]
struct SeenIds {
    order: VecDeque<String>,
    set: HashSet<String>,
}

impl SeenIds {
    const CAP: usize = 512;

    /// true — id новий (і запам'ятовується); false — дублікат.
    fn is_new(&mut self, id: &str) -> bool {
        if id.is_empty() {
            return true;
        }
        if !self.set.insert(id.to_string()) {
            return false;
        }
        self.order.push_back(id.to_string());
        if self.order.len() > Self::CAP {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
        true
    }
}

/// Наступний текстовий кадр WebSocket як JSON (Ping обслуговується тут).
async fn read_frame(ws: &mut Ws, keepalive: f64) -> Result<Value, TwitchError> {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs_f64(keepalive + 10.0), ws.next())
            .await
            .map_err(|_| TwitchError::Net("немає відповіді від Twitch".into()))?;
        let msg = match msg {
            None => return Err(TwitchError::Net("WebSocket закрито".into())),
            Some(Err(e)) => return Err(TwitchError::Net(e.to_string())),
            Some(Ok(m)) => m,
        };
        match msg {
            Message::Text(t) => return Ok(serde_json::from_str(&t.to_string()).unwrap_or(Value::Null)),
            Message::Ping(p) => {
                let _ = ws.send(Message::Pong(p)).await;
            }
            Message::Close(c) => return Err(TwitchError::Net(format!("WebSocket закрито ({c:?})"))),
            _ => {}
        }
    }
}

/// Підключення до чату через EventSub WebSocket з автоматичним перепідключенням.
pub struct TwitchChat {
    pub auth: Arc<TwitchAuth>,
    pub helix: Helix,
    pub channel: String,
    broadcaster_id: RwLock<Option<String>>,
    connected: watch::Sender<bool>,
    seen: std::sync::Mutex<SeenIds>,
}

impl TwitchChat {
    pub fn new(auth: Arc<TwitchAuth>, http: reqwest::Client, channel: &str) -> Self {
        Self {
            helix: Helix::new(auth.clone(), http),
            auth,
            channel: channel.into(),
            broadcaster_id: RwLock::new(None),
            connected: watch::channel(false).0,
            seen: Default::default(),
        }
    }

    pub fn is_connected(&self) -> bool {
        *self.connected.borrow()
    }
    pub fn connected_rx(&self) -> watch::Receiver<bool> {
        self.connected.subscribe()
    }

    pub async fn say(&self, text: &str, reply_to: Option<&str>) {
        let Some(bid) = self.broadcaster_id.read().await.clone() else {
            tracing::info!("[чат офлайн] {text}");
            return;
        };
        if let Err(e) = self.helix.send_chat(&bid, text, reply_to).await {
            tracing::warn!("Помилка надсилання в чат: {e}");
        }
    }

    pub async fn run(self: Arc<Self>, handler: Handler) {
        let backoff = AtomicU64::new(1);
        let mut auth_rx = self.auth.subscribe();
        let mut retry = 30u64;
        loop {
            // поки немає авторизації — чекаємо на неї; після тимчасової невдачі (мережа) пробуємо знову з паузами (B-05)
            while !*auth_rx.borrow_and_update() {
                tokio::select! {
                    r = auth_rx.changed() => {
                        if r.is_err() {
                            return;
                        }
                    }
                    _ = tokio::time::sleep(Duration::from_secs(retry)) => {
                        if self.auth.needs_retry() {
                            self.auth.validate().await;
                            retry = (retry * 2).min(300);
                        }
                    }
                }
            }
            retry = 30;
            let result: Result<(), TwitchError> = async {
                if self.broadcaster_id.read().await.is_none() {
                    match self.helix.get_user_id(&self.channel).await? {
                        Some(id) => *self.broadcaster_id.write().await = Some(id),
                        None => {
                            tracing::error!("Канал «{}» не знайдено на Twitch — перевірте config.toml", self.channel);
                            tokio::time::sleep(Duration::from_secs(30)).await;
                            return Ok(());
                        }
                    }
                }
                self.session(EVENTSUB_WS, &handler, &backoff).await
            }
            .await;
            match result {
                Ok(()) => backoff.store(1, Ordering::Relaxed),
                Err(TwitchError::Auth(e)) => {
                    tracing::error!("{e}");
                    self.auth.set_authorized(false);
                }
                Err(TwitchError::Net(e)) => {
                    tracing::warn!("Зв'язок з Twitch втрачено ({e}), перепідключаюсь через {}с", backoff.load(Ordering::Relaxed));
                }
            }
            self.connected.send_replace(false);
            let b = backoff.load(Ordering::Relaxed).max(1);
            tokio::time::sleep(Duration::from_secs(b)).await;
            backoff.store((b * 2).min(60), Ordering::Relaxed);
        }
    }

    /// Обробляє сповіщення EventSub: відкидає дублікати й власні повідомлення бота.
    fn on_notification(&self, data: &Value, handler: &Handler) {
        let payload = &data["payload"];
        if payload["subscription"]["type"] != "channel.chat.message" {
            return;
        }
        if let Some(id) = data["metadata"]["message_id"].as_str() {
            if !self.seen.lock().unwrap().is_new(id) {
                return;
            }
        }
        let cm = ChatMessage::from_event(&payload["event"]);
        if Some(&cm.user_id) != self.auth.user_id().as_ref() {
            handler(cm);
        }
    }

    /// Одна сесія WebSocket. Повертається лише з помилкою; на `session_reconnect` нове з'єднання
    /// піднімається, поки старе ще живе, і старе закривається після `session_welcome` нового (M-31).
    async fn session(&self, url: &str, handler: &Handler, backoff: &AtomicU64) -> Result<(), TwitchError> {
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.map_err(|e| TwitchError::Net(e.to_string()))?;
        let mut keepalive = 40.0f64;
        let mut first = true;
        loop {
            let data = read_frame(&mut ws, keepalive).await?;
            let payload = &data["payload"];
            match data["metadata"]["message_type"].as_str().unwrap_or("") {
                "session_welcome" => {
                    let sess = &payload["session"];
                    keepalive = sess["keepalive_timeout_seconds"].as_f64().unwrap_or(30.0);
                    if first {
                        let bid = self.broadcaster_id.read().await.clone().unwrap_or_default();
                        self.helix.subscribe_chat(sess["id"].as_str().unwrap_or(""), &bid).await?;
                        first = false;
                    }
                    backoff.store(1, Ordering::Relaxed); // з'єднання встановлено — наступна пауза знову починається з 1 с (M-32)
                    self.connected.send_replace(true);
                    tracing::info!("Чат підключено: #{} (бот: {})", self.channel, self.auth.login().unwrap_or_default());
                }
                "notification" => self.on_notification(&data, handler),
                "session_reconnect" => {
                    tracing::info!("Twitch просить перепідключитися");
                    let Some(new_url) = payload["session"]["reconnect_url"].as_str() else {
                        return Err(TwitchError::Net("Twitch не надіслав адресу для перепідключення".into()));
                    };
                    let (mut nws, _) = tokio_tungstenite::connect_async(new_url).await.map_err(|e| TwitchError::Net(e.to_string()))?;
                    // чекаємо welcome нового з'єднання; повідомлення, що прийдуть на нього раніше, не губимо
                    let new_keepalive = loop {
                        let d = read_frame(&mut nws, keepalive).await?;
                        match d["metadata"]["message_type"].as_str().unwrap_or("") {
                            "session_welcome" => break d["payload"]["session"]["keepalive_timeout_seconds"].as_f64().unwrap_or(30.0),
                            "notification" => self.on_notification(&d, handler),
                            _ => {}
                        }
                    };
                    // забираємо те, що встигло прийти зі старого з'єднання, і закриваємо його
                    while let Some(Some(Ok(m))) = ws.next().now_or_never() {
                        if let Message::Text(t) = m {
                            let d: Value = serde_json::from_str(&t.to_string()).unwrap_or(Value::Null);
                            if d["metadata"]["message_type"] == "notification" {
                                self.on_notification(&d, handler);
                            }
                        }
                    }
                    let _ = tokio::time::timeout(Duration::from_secs(2), ws.close(None)).await;
                    ws = nws;
                    keepalive = new_keepalive;
                    backoff.store(1, Ordering::Relaxed);
                }
                "revocation" => {
                    return Err(TwitchError::Auth(format!(
                        "Twitch відкликав підписку: {}",
                        payload["subscription"]["status"].as_str().unwrap_or("")
                    )))
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_of(url: &str) -> String {
        url.split('&').find_map(|p| p.strip_prefix("state=")).unwrap_or("").to_string()
    }

    fn auth_in(dir: &std::path::Path) -> TwitchAuth {
        TwitchAuth::new("cid", "sec", dir.join("token.json"), "http://localhost:17777/auth/callback".into(), reqwest::Client::new())
    }

    #[test]
    fn parses_event() {
        let ev = json!({
            "message_id": "m1", "chatter_user_id": "42", "chatter_user_login": "pipa", "chatter_user_name": "Pipa",
            "message": {"text": "@Bot !трек обійми"}, "reply": {"parent_user_login": "bot"},
            "badges": [{"set_id": "subscriber"}, {"set_id": "vip"}]
        });
        let m = ChatMessage::from_event(&ev);
        assert_eq!(m.text, "!трек обійми");
        assert_eq!(m.reply_parent_login, "bot");
        assert!(m.is_sub() && m.is_vip() && !m.is_mod());
        assert_eq!(m.display_name, "Pipa");
    }

    #[test]
    fn reply_prefix_is_safe_on_case_folding() {
        // Kelvin sign U+212A у нижньому регістрі стає «k» (інша довжина в байтах): раніше це була паніка
        let ev = json!({"message": {"text": "@bob\u{212A} !трек x"}, "reply": {"parent_user_login": "bobk"}});
        assert_eq!(ChatMessage::from_event(&ev).text, "!трек x");
        // префікс з відображуваним ім'ям (не латиниця)
        let ev = json!({"message": {"text": "@Бот !черга"}, "reply": {"parent_user_login": "bot_login", "parent_user_name": "Бот"}});
        assert_eq!(ChatMessage::from_event(&ev).text, "!черга");
        // чужий «@» на початку не чіпаємо
        let ev = json!({"message": {"text": "@хтось !черга"}, "reply": {"parent_user_login": "bot"}});
        assert_eq!(ChatMessage::from_event(&ev).text, "@хтось !черга");
    }

    #[test]
    fn invisible_chars_are_trimmed() {
        let ev = json!({"message": {"text": "!скіп \u{E0000}"}});
        assert_eq!(ChatMessage::from_event(&ev).text, "!скіп");
        assert_eq!(trim_invisible("\u{200B}!х\u{FEFF} \u{200D}"), "!х");
        assert_eq!(trim_invisible("  звичайний  "), "звичайний");
    }

    #[test]
    fn auth_url() {
        let a = TwitchAuth::new("cid", "sec", std::env::temp_dir().join("nope.json"), "http://localhost:17777/auth/callback".into(), reqwest::Client::new());
        let u = a.authorize_url();
        assert!(u.starts_with(AUTH_URL) && u.contains("client_id=cid") && u.contains("user%3Aread%3Achat"));
    }

    #[test]
    fn state_is_fresh_and_single_use() {
        let d = tempfile::tempdir().unwrap();
        let a = auth_in(d.path());
        let (s1, s2) = (state_of(&a.authorize_url()), state_of(&a.authorize_url()));
        assert_ne!(s1, s2);
        assert!(!a.take_state("чужий"));
        assert!(a.take_state(&s1));
        assert!(!a.take_state(&s1), "state одноразовий");
        assert!(a.take_state(&s2));
    }

    #[test]
    fn expired_state_is_rejected() {
        let d = tempfile::tempdir().unwrap();
        let a = auth_in(d.path());
        let s = state_of(&a.authorize_url());
        a.states.lock().unwrap()[0].1 = Instant::now() - STATE_TTL - Duration::from_secs(1);
        assert!(!a.take_state(&s));
    }

    #[test]
    fn broken_token_file_is_quarantined_and_save_is_atomic() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("token.json");
        std::fs::write(&p, "{\"access_token\": \"abc").unwrap();
        let a = auth_in(d.path());
        assert!(!a.has_refresh() && a.access_token().is_none());
        assert_eq!(std::fs::read_to_string(d.path().join("token.json.bad")).unwrap(), "{\"access_token\": \"abc");
        {
            let mut t = a.tokens.write().unwrap();
            t.access = Some("A".into());
            t.refresh = Some("R".into());
        }
        a.save();
        let b = auth_in(d.path());
        assert_eq!((b.access_token().as_deref(), b.has_refresh()), (Some("A"), true));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 2, "лише token.json і token.json.bad, без tmp");
    }

    #[test]
    fn duplicate_notifications_are_dropped() {
        let mut s = SeenIds::default();
        assert!(s.is_new("a"));
        assert!(!s.is_new("a"));
        assert!(s.is_new(""));
        assert!(s.is_new(""));
        for i in 0..SeenIds::CAP + 5 {
            s.is_new(&format!("id{i}"));
        }
        assert!(s.is_new("a"), "старі id витісняються");
        assert!(s.set.len() <= SeenIds::CAP + 1);
    }

    #[test]
    fn ct_eq_works() {
        assert!(ct_eq("abc", "abc"));
        assert!(!ct_eq("abc", "abd"));
        assert!(!ct_eq("abc", "abcd"));
    }
}
