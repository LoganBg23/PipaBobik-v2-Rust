//! Команди чату.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, RwLock};

use crate::access::Access;
use crate::config::Config;
use crate::jukebox::{BoxFut, Jukebox, Place};
use crate::music::MusicSource;
use crate::track::{extract_video_id, fmt_time, Track};
use crate::twitch::{trim_invisible, ChatMessage};

/// «@бот іди нахуй» і подібне (іді/иди/йди/пішов…, «на хуй», «нахер»).
static INSULT: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| {
    regex::Regex::new(r"(?i)(?:\b(?:[іиi]д[іиi]|йди|пішов|пiшов|пошел|пошёл|вали)\b.{0,15}?на\s*(?:хуй|хер|х\*й|хyй))|(?:на\s*(?:хуй|хер)\s*(?:[іиi]д[іиi]|йди)\b)").unwrap()
});

/// Надіслати в чат: (текст, на яке повідомлення відповісти).
pub type Say = Arc<dyn Fn(String, Option<String>) -> BoxFut<'static, ()> + Send + Sync>;

/// «1:30», «90» — абсолютна позиція; «+30», «-1:00» — зсув від поточної.
pub fn parse_seek(arg: &str, current: f64) -> Option<f64> {
    let a: String = arg.trim().replace(',', ".").chars().filter(|c| *c != ' ').collect();
    if a.is_empty() {
        return None;
    }
    let (sign, rest) = match a.chars().next() {
        Some('+') => (1.0, &a[1..]),
        Some('-') => (-1.0, &a[1..]),
        _ => (0.0, a.as_str()),
    };
    let parts: Vec<f64> = rest.split(':').map(|x| x.parse::<f64>()).collect::<Result<_, _>>().ok()?;
    if parts.is_empty() || parts.len() > 3 || parts.iter().any(|x| *x < 0.0 || !x.is_finite()) {
        return None;
    }
    let sec = parts.iter().fold(0.0, |acc, x| acc * 60.0 + x);
    let target = if sign != 0.0 { current + sign * sec } else { sec };
    // «1e308:1e308» дає нескінченність уже після згортки; зверху обмежуємо добою
    if !target.is_finite() {
        return None;
    }
    Some(target.clamp(0.0, MAX_SEEK_SECS))
}

/// Найдальша позиція перемотки, яку приймаємо від чату (доба).
const MAX_SEEK_SECS: f64 = 86_400.0;

/// `50`, `50%` — абсолютна гучність; `+10`, `-5` — зсув від поточної. Результат у межах 0..=100.
pub fn parse_volume(arg: &str, current: i64) -> Option<i64> {
    let a = arg.trim().trim_end_matches('%').trim();
    let relative = a.starts_with('+') || a.starts_with('-');
    let v: i64 = a.parse().ok()?;
    Some(if relative { current.saturating_add(v) } else { v }.clamp(0, 100))
}

/// Якщо аргумент складається лише з цифр — це номер у черзі (B-06). Переповнення дає `usize::MAX`.
fn pure_number(arg: &str) -> Option<usize> {
    let a = arg.trim();
    (!a.is_empty() && a.chars().all(|c| c.is_ascii_digit())).then(|| a.parse().unwrap_or(usize::MAX))
}

/// Безпечний для повтору в чаті вигляд запиту глядача (M-47): без посилань, доменів, «@», початкових `/` `!` `.`,
/// невидимих символів; обрізаний до 60 символів. Порожній результат — «…».
pub fn safe_echo(s: &str) -> String {
    fn looks_like_domain(w: &str) -> bool {
        match w.trim_end_matches(|c: char| !c.is_alphanumeric()).rsplit_once('.') {
            Some((head, tld)) => !head.is_empty() && tld.chars().count() >= 2 && tld.chars().all(|c| c.is_alphabetic()) && head.chars().next_back().is_some_and(|c| c.is_alphanumeric()),
            None => false,
        }
    }
    let kept: Vec<&str> = trim_invisible(s)
        .split_whitespace()
        .filter(|w| {
            let l = w.to_lowercase();
            !(l.contains("://") || l.starts_with("www.") || l.contains('@') || looks_like_domain(w))
        })
        .collect();
    let joined = kept.join(" ");
    let cleaned: String = trim_invisible(joined.trim_start_matches(|c: char| matches!(c, '/' | '!' | '.' | '\\' | '#' | '$')))
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    if cleaned.is_empty() { "…".into() } else { cleaned }
}

/// Обмеження «шумних» відповідей (`!шоце`, `!черга`, підказка, відмови): раз на `USER_SECS` від користувача
/// на команду й не більше `GLOBAL_MAX` за `GLOBAL_SECS` загалом (B-20).
#[derive(Default)]
struct NoisyLimiter {
    per_user: HashMap<String, std::time::Instant>,
    global: VecDeque<std::time::Instant>,
}

impl NoisyLimiter {
    const USER_SECS: u64 = 7;
    const GLOBAL_MAX: usize = 10;
    const GLOBAL_SECS: u64 = 10;

    fn allow(&mut self, key: &str, now: std::time::Instant) -> bool {
        use std::time::Duration;
        if self.per_user.len() > 2000 {
            self.per_user.retain(|_, t| now.saturating_duration_since(*t) < Duration::from_secs(Self::USER_SECS));
        }
        if self.per_user.get(key).is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_secs(Self::USER_SECS)) {
            return false;
        }
        while self.global.front().is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(Self::GLOBAL_SECS)) {
            self.global.pop_front();
        }
        if self.global.len() >= Self::GLOBAL_MAX {
            return false;
        }
        self.global.push_back(now);
        self.per_user.insert(key.to_string(), now);
        true
    }
}

pub fn minutes(sec: u64) -> String {
    if sec < 60 {
        "менш ніж хвилину".into()
    } else {
        format!("~{} хв", ((sec as f64) / 60.0).round() as u64)
    }
}

pub struct Commands {
    pub cfg: Arc<RwLock<Config>>,
    pub jb: Arc<Jukebox>,
    pub music: Arc<MusicSource>,
    say: Say,
    table: RwLock<HashMap<String, String>>,
    /// Логін акаунта бота в Twitch — щоб упізнати «@бот …».
    bot_login: RwLock<String>,
    /// Коли кому востаннє відповідали на «іди нахуй» — щоб не перетворити чат на перепалку.
    insult_at: std::sync::Mutex<HashMap<String, std::time::Instant>>,
    /// Ліміт «шумних» команд (B-20).
    noisy: std::sync::Mutex<NoisyLimiter>,
    /// Що замовляли й дослуховували глядачі, улюблені, смак.
    pub viewers: Arc<crate::viewers::Viewers>,
    advice_at: std::sync::Mutex<HashMap<String, std::time::Instant>>,
    radio_cache: std::sync::Mutex<HashMap<String, (f64, Vec<Track>)>>,
}

const KEYS: &[&str] = &["request", "now", "skip", "queue", "wrong", "volume", "seek", "pause", "play", "ban", "ban_artist", "help", "fav", "favs", "advice"];
/// «!трек улюблений», «!трек порада» — замовити з улюблених чи пораду.
const FAV_WORDS: &[&str] = &["улюблений", "улюблене", "улюблені", "улюблену", "fav", "favorite"];
const ADVICE_WORDS: &[&str] = &["порада", "пораду", "advice"];
/// Пауза між порадами для одного глядача, секунд.
const ADVICE_COOLDOWN: u64 = 20;
/// Скільки зберігати «радіо» для треку, секунд.
const RADIO_TTL: f64 = 1800.0;

impl Commands {
    pub fn new(cfg: Arc<RwLock<Config>>, jb: Arc<Jukebox>, music: Arc<MusicSource>, say: Say) -> Arc<Self> {
        let me = Arc::new(Self { cfg, jb, music, say, table: RwLock::new(HashMap::new()), bot_login: RwLock::new(String::new()), insult_at: Default::default(), noisy: Default::default(), viewers: Arc::new(crate::viewers::Viewers::load(&crate::paths::data_dir())), advice_at: Default::default(), radio_cache: Default::default() });
        me.rebuild();
        me
    }

    /// Перечитує назви команд (після змін у застосунку).
    pub fn rebuild(&self) {
        let cfg = self.cfg.read().unwrap();
        let mut table = HashMap::new();
        for key in KEYS {
            for alias in cfg.commands(key) {
                table.entry(alias.to_lowercase()).or_insert_with(|| key.to_string());
            }
        }
        *self.table.write().unwrap() = table;
    }

    pub fn first(&self, key: &str) -> String {
        self.cfg.read().unwrap().commands(key).into_iter().next().unwrap_or_else(|| format!("!{key}"))
    }

    /// Модератор, стрімерка або адмін з config.toml.
    pub fn privileged(&self, m: &ChatMessage) -> bool {
        m.is_broadcaster() || Access::new(&self.cfg.read().unwrap()).roles_of(m).contains("mods")
    }

    fn can(&self, m: &ChatMessage, key: &str) -> bool {
        Access::new(&self.cfg.read().unwrap()).can(m, key)
    }

    /// Чи можна відповісти на «шумну» команду: модератори й стрімерка без обмежень, решта — з лімітом (B-20).
    fn noisy_ok(&self, m: &ChatMessage, what: &str) -> bool {
        if self.privileged(m) {
            return true;
        }
        let who = if m.user_id.is_empty() { m.login.as_str() } else { m.user_id.as_str() };
        self.noisy.lock().unwrap().allow(&format!("{who}:{what}"), std::time::Instant::now())
    }

    async fn reply(&self, m: &ChatMessage, text: impl Into<String>) {
        (self.say)(text.into(), Some(m.message_id.clone())).await;
    }

    /// Відповідь за шаблоном з налаштувань (⚙ → «Повідомлення в чат»); {нік} підставляється завжди.
    async fn reply_msg(&self, m: &ChatMessage, key: &str, mut vars: Vec<(&str, String)>) {
        vars.push(("нік", m.display_name.clone()));
        let text = crate::messages::render(&self.cfg.read().unwrap(), key, &vars);
        self.reply(m, text).await;
    }

    pub fn set_bot_login(&self, login: &str) {
        let l = login.trim().trim_start_matches('@').to_lowercase();
        if *self.bot_login.read().unwrap() != l {
            *self.bot_login.write().unwrap() = l;
        }
    }

    /// «@pipabobik_bot іди нахуй» → «сам іди» (текст змінюється в застосунку).
    pub fn is_insult(&self, m: &ChatMessage) -> bool {
        let bot = self.bot_login.read().unwrap().clone();
        if bot.is_empty() || m.login.eq_ignore_ascii_case(&bot) {
            return false;
        }
        let low = m.text.to_lowercase();
        // `from_event` прибирає початкове «@бот» з відповіді, тож перевіряємо ще й автора батьківського повідомлення (M-29)
        let addressed = low.contains(&format!("@{bot}")) || m.reply_parent_login.eq_ignore_ascii_case(&bot);
        addressed && INSULT.is_match(&low)
    }

    async fn on_mention(&self, m: &ChatMessage) {
        if !self.is_insult(m) {
            return;
        }
        {
            let mut at = self.insult_at.lock().unwrap();
            let now = std::time::Instant::now();
            if at.get(&m.user_id).is_some_and(|t| now.duration_since(*t).as_secs() < 30) {
                return;
            }
            at.insert(m.user_id.clone(), now);
        }
        tracing::info!("{} посилає бота — відповідаю", m.login);
        self.reply_msg(m, "insult", vec![]).await;
    }

    pub async fn handle(&self, m: ChatMessage) {
        if !m.text.starts_with('!') {
            return self.on_mention(&m).await;
        }
        let mut parts = m.text.splitn(2, char::is_whitespace);
        let name = parts.next().unwrap_or("").to_lowercase();
        let arg = trim_invisible(parts.next().unwrap_or("")).to_string();
        let Some(key) = self.table.read().unwrap().get(&name).cloned() else { return };
        tracing::info!("{}: {}", m.login, m.text);
        if !self.can(&m, &key) {
            if !self.noisy_ok(&m, "deny") {
                return;
            }
            return self.deny(&m, &key).await;
        }
        if matches!(key.as_str(), "now" | "queue" | "help") && !self.noisy_ok(&m, &key) {
            return;
        }
        match key.as_str() {
            "request" => self.cmd_request(&m, &arg).await,
            "now" => self.cmd_now(&m).await,
            "skip" => self.cmd_skip(&m, &arg).await,
            "queue" => self.cmd_queue(&m).await,
            "wrong" => self.cmd_wrong(&m).await,
            "volume" => self.cmd_volume(&m, &arg).await,
            "seek" => self.cmd_seek(&m, &arg).await,
            "pause" => self.cmd_pause(&m).await,
            "play" => self.cmd_play(&m).await,
            "ban" => self.cmd_ban(&m, &arg).await,
            "ban_artist" => self.cmd_ban_artist(&m, &arg).await,
            "help" => self.cmd_help(&m).await,
            "fav" => self.cmd_fav(&m).await,
            "favs" => self.cmd_favs(&m).await,
            "advice" => self.cmd_advice(&m).await,
            _ => {}
        }
    }

    // ── для всіх ──
    async fn cmd_request(&self, m: &ChatMessage, arg: &str) {
        if arg.is_empty() {
            return self.reply(m, format!("напиши назву: {} виконавець — пісня 🎵", self.first("request"))).await;
        }
        let lim = Access::new(&self.cfg.read().unwrap()).limits(m);
        if let Some(r) = self.jb.check_user(&m.user_id, false, Some(&lim)) {
            return self.reply(m, r).await;
        }
        let word = arg.trim().trim_start_matches('!').to_lowercase();
        let from_favs = FAV_WORDS.contains(&word.as_str());
        let from_advice = ADVICE_WORDS.contains(&word.as_str());
        if (from_favs || from_advice) && !self.viewers_on() {
            return self.reply(m, "улюблені й поради на цьому каналі вимкнено").await;
        }
        let candidates: Vec<Track> = if from_favs {
            // випадковий трек з улюблених (того, що вже в черзі, не дублюємо)
            let in_queue: std::collections::HashSet<String> = self.jb.state()["queue"].as_array().into_iter().flatten().filter_map(|t| t["video_id"].as_str().map(String::from)).collect();
            let mut favs: Vec<Track> = self.viewers.favorites(&m.user_id).into_iter().filter(|e| !in_queue.contains(&e.video_id)).map(|e| e.track()).collect();
            if favs.is_empty() {
                return self.reply_msg(m, "favs_empty", vec![("улюблене", self.first("fav"))]).await;
            }
            use rand::seq::SliceRandom;
            favs.shuffle(&mut rand::rng());
            favs.truncate(5);
            favs
        } else if from_advice {
            match self.viewers.take_advice(&m.user_id) {
                Some(t) => vec![t],
                None => return self.reply(m, format!("спершу напиши {} — я підберу трек під твій смак 🎧", self.first("advice"))).await,
            }
        } else if let Some(vid) = extract_video_id(arg) {
            self.music.by_id(&vid).await.into_iter().collect()
        } else if arg.contains("list=") && arg.contains("http") {
            return self.reply(m, "плейлисти замовляти не можна — лише окремі треки 🙂").await;
        } else {
            let only = self.cfg.read().unwrap().raw["rules"]["only_songs"].as_bool().unwrap_or(true);
            self.music.search(arg, only).await
        };
        if candidates.is_empty() {
            return self.reply_msg(m, "not_found", vec![("запит", safe_echo(arg))]).await;
        }
        // Беремо лише найкращий збіг пошуку. Якщо його не можна додати (заборонений, задовгий, уже в черзі),
        // відмовляємо за його причиною, а не мовчки підсовуємо наступний результат (кавер, іншу версію) (M-24).
        let Some(mut chosen) = candidates.into_iter().next() else {
            return self.reply_msg(m, "not_found", vec![("запит", safe_echo(arg))]).await;
        };
        // заборонений виконавець: з невеликим шансом трек усе ж проходить (російську музику це не стосується —
        // її далі відсіює filter_reason, а бан самого треку діє завжди)
        let lucky_artist = self.jb.only_artist_banned(&chosen).filter(|_| {
            let chance = self.jb.banned_artist_chance();
            chance > 0.0 && rand::random::<f64>() * 100.0 < chance
        });
        chosen.lucky = lucky_artist.is_some();
        if let Some(r) = self.jb.check(&chosen, false, Some(&lim)) {
            return self.reply(m, r).await;
        }
        if let Some(ru) = self.jb.filter_reason(&chosen).await {
            // не підсовуємо інший трек замість забороненого — просто відмовляємо
            self.jb.ban_track(&chosen, &ru);
            return self.reply(m, format!("{} — {ru}. Російське тут не граємо 🇺🇦", chosen.label())).await;
        }
        // повторна перевірка: поки шукали, ліміти могли змінитися
        if let Some(r) = self.jb.check_user(&m.user_id, false, Some(&lim)) {
            return self.reply(m, r).await;
        }
        let dur = if chosen.duration > 0 { fmt_time(chosen.duration as f64) } else { String::new() };
        let label = chosen.label();
        let ordered = self.viewers_on().then(|| chosen.clone());
        // перевірка дубліката й вставка під одним локом: двоє глядачів із однаковим замовленням не додадуть трек двічі (M-23)
        let Some(pos) = self.jb.try_add(chosen, &m.user_id, &m.display_name, false) else {
            return self.reply(m, format!("{label} вже є в черзі 😉")).await;
        };
        if let Some(t) = ordered {
            self.viewers.ordered(&m.user_id, &m.login, &m.display_name, &t);
        }
        let when = if self.jb.is_active() {
            let wait = self.jb.eta(pos);
            if wait < 15 { "грає наступним".to_string() } else { format!("заграє через {}", minutes(wait)) }
        } else {
            "заграє, коли почнеться музика".to_string()
        };
        if let Some(a) = lucky_artist {
            let chance = self.jb.banned_artist_chance();
            return self.reply(m, format!("🎲 Пощастило ({}%)! {a} заборонений на каналі, але цього разу проскочив: {label} — {when}", fmt_pct(chance))).await;
        }
        self.reply_msg(m, "added", vec![("трек", label), ("тривалість", dur), ("місце", pos.to_string()), ("коли", when)]).await;
    }

    pub fn viewers_on(&self) -> bool {
        self.cfg.read().unwrap().raw["viewers"]["enabled"].as_bool().unwrap_or(true)
    }

    /// «!улюблене» — додати в свої улюблені трек, що грає.
    async fn cmd_fav(&self, m: &ChatMessage) {
        if !self.viewers_on() {
            return self.reply(m, "улюблені на цьому каналі вимкнено").await;
        }
        let Some((_, t)) = self.jb.now() else {
            return self.reply(m, "зараз нічого не грає — нема що додати в улюблені 🙂").await;
        };
        if self.viewers.add_fav(&m.user_id, &m.login, &m.display_name, &t) {
            self.reply_msg(m, "fav_added", vec![("трек", t.label()), ("замовити", self.first("request"))]).await;
        } else {
            self.reply(m, format!("{} уже в твоїх улюблених 💖", t.label())).await;
        }
    }

    /// «!улюблені» — три найулюбленіші треки глядача.
    async fn cmd_favs(&self, m: &ChatMessage) {
        if !self.viewers_on() {
            return self.reply(m, "улюблені на цьому каналі вимкнено").await;
        }
        let favs = self.viewers.favorites(&m.user_id);
        if favs.is_empty() {
            return self.reply_msg(m, "favs_empty", vec![("улюблене", self.first("fav"))]).await;
        }
        let list: Vec<String> = favs.iter().take(3).enumerate().map(|(i, e)| format!("{}) {}", i + 1, e.label())).collect();
        let more = if favs.len() > 3 { format!(" …усього {}", favs.len()) } else { String::new() };
        self.reply_msg(m, "favs", vec![("список", format!("{}{more}", list.join(" · "))), ("кількість", favs.len().to_string()), ("замовити", self.first("request"))]).await;
    }

    async fn radio(&self, video_id: &str) -> Vec<Track> {
        if let Some((at, list)) = self.radio_cache.lock().unwrap().get(video_id) {
            if crate::track::now_secs() - at < RADIO_TTL {
                return list.clone();
            }
        }
        let list = self.music.radio(video_id).await;
        let mut c = self.radio_cache.lock().unwrap();
        if c.len() > 200 {
            c.clear();
        }
        c.insert(video_id.to_string(), (crate::track::now_secs(), list.clone()));
        list
    }

    /// Підбір треку під смак глядача: «радіо» YouTube Music для 2–3 його найулюбленіших треків.
    /// Вище — трек, що є в радіо кількох улюблених одразу, і знайомий глядачеві виконавець;
    /// уже чуте, заборонене й те, що не пройде фільтри, — відкидається.
    pub async fn advise(&self, uid: &str) -> Option<Track> {
        let mut seeds: Vec<Track> = self.viewers.favorites(uid).into_iter().take(3).map(|e| e.track()).collect();
        if seeds.len() < 3 {
            for e in self.viewers.history(uid) {
                if seeds.len() >= 3 {
                    break;
                }
                if !seeds.iter().any(|s| s.video_id == e.video_id) {
                    seeds.push(e.track());
                }
            }
        }
        if seeds.is_empty() {
            // глядача ще не знаємо — радимо за смаком каналу
            seeds = self.viewers.channel_top(3).into_iter().map(|(e, _)| e.track()).collect();
        }
        if seeds.is_empty() {
            return None;
        }
        let mut skip = self.viewers.known_ids(uid);
        skip.extend(self.viewers.advised(uid));
        skip.extend(self.jb.state()["queue"].as_array().into_iter().flatten().filter_map(|t| t["video_id"].as_str().map(String::from)));
        if let Some((_, t)) = self.jb.now() {
            skip.insert(t.video_id);
        }
        let artists = self.viewers.artists(uid);
        let mut radios = Vec::new();
        for seed in &seeds {
            radios.push(self.radio(&seed.video_id).await);
        }
        for t in crate::viewers::rank_radio(&radios, &skip, &artists).into_iter().take(8) {
            if self.jb.is_banned(&t) || self.jb.check(&t, false, None).is_some() {
                continue;
            }
            if self.jb.filter_reason(&t).await.is_some() {
                continue;
            }
            return Some(t);
        }
        None
    }

    /// «!порада» — трек, максимально схожий на смак глядача.
    async fn cmd_advice(&self, m: &ChatMessage) {
        if !self.viewers_on() {
            return self.reply(m, "поради на цьому каналі вимкнено").await;
        }
        let left = {
            let mut at = self.advice_at.lock().unwrap();
            let now = std::time::Instant::now();
            let left = at.get(&m.user_id).map(|t| ADVICE_COOLDOWN.saturating_sub(now.duration_since(*t).as_secs())).unwrap_or(0);
            if left == 0 {
                at.insert(m.user_id.clone(), now);
            }
            left
        };
        if left > 0 {
            return self.reply(m, format!("наступна порада — через {left} с 🙂")).await;
        }
        match self.advise(&m.user_id).await {
            Some(t) => {
                let label = t.label();
                let dur = if t.duration > 0 { fmt_time(t.duration as f64) } else { String::new() };
                self.viewers.set_advice(&m.user_id, t);
                self.reply_msg(m, "advice", vec![("трек", label), ("тривалість", dur), ("замовити", self.first("request"))]).await;
            }
            None => self.reply_msg(m, "advice_none", vec![]).await,
        }
    }

    async fn cmd_now(&self, m: &ChatMessage) {
        let Some((_, t)) = self.jb.now() else {
            if !self.jb.is_active() {
                return self.reply(m, "музика зараз вимкнена 🔇").await;
            }
            return self.reply_msg(m, "now_empty", vec![("замовити", self.first("request"))]).await;
        };
        let pos = fmt_time(self.jb.player.position());
        let dur = if t.duration > 0 { fmt_time(t.duration as f64) } else { String::new() };
        let who = if t.source == "request" { format!("замовив(ла) @{}", t.requested_by) } else { "з плейлиста стримерки".into() };
        self.reply_msg(m, "now", vec![("трек", t.label()), ("позиція", pos), ("тривалість", dur), ("хто", who), ("посилання", t.url())]).await;
    }

    async fn cmd_queue(&self, m: &ChatMessage) {
        let q = self.jb.queue();
        if q.is_empty() {
            return self.reply_msg(m, "queue_empty", vec![("замовити", self.first("request"))]).await;
        }
        let items: Vec<String> = q.iter().take(4).enumerate().map(|(i, t)| format!("{}) {} (@{})", i + 1, t.label(), t.requested_by)).collect();
        let more = if q.len() > 4 { format!(" …і ще {}", q.len() - 4) } else { String::new() };
        self.reply_msg(m, "queue", vec![("список", format!("{}{more}", items.join(" · "))), ("кількість", q.len().to_string())]).await;
    }

    async fn cmd_wrong(&self, m: &ChatMessage) {
        match self.jb.remove_last_by(&m.user_id) {
            Some(t) => self.reply_msg(m, "wrong", vec![("трек", t.label())]).await,
            None => self.reply(m, "у тебе немає треків у черзі").await,
        }
    }

    pub fn help_text(&self, m: &ChatMessage) -> String {
        let c = |k: &str| self.first(k);
        let mut hints: Vec<(&str, String)> = vec![
            ("request", format!("{} назва — замовити", c("request"))),
            ("now", format!("{} — що грає", c("now"))),
            ("queue", format!("{} — черга", c("queue"))),
            ("wrong", format!("{} — прибрати свій трек", c("wrong"))),
            ("fav", format!("{} — в улюблені", c("fav"))),
            ("favs", format!("{} улюблений — з улюблених", c("request"))),
            ("advice", format!("{} — порада за смаком", c("advice"))),
            ("skip", format!("{} — пропустити", c("skip"))),
            ("volume", format!("{} 0-100 або +10 / -10", c("volume"))),
            ("seek", format!("{} 1:30 або +30", c("seek"))),
            ("pause", c("pause")),
            ("play", c("play")),
            ("ban", format!("{} [назва] — заборонити пісню", c("ban"))),
            ("ban_artist", format!("{} [виконавець] — заборонити виконавця", c("ban_artist"))),
        ];
        if self.privileged(m) {
            if let Some(h) = hints.iter_mut().find(|h| h.0 == "skip") {
                h.1 = format!("{} [назва] — пропустити", c("skip"));
            }
        }
        if !self.viewers_on() {
            hints.retain(|h| !matches!(h.0, "fav" | "favs" | "advice"));
        }
        let cfg = self.cfg.read().unwrap().clone();
        let acc = Access::new(&cfg);
        // приховані стрімеркою команди не показуються в списку (але працюють, якщо дозволені)
        let hidden = cfg.str_list("help", "hidden");
        let parts: Vec<String> = hints
            .into_iter()
            .filter(|(k, _)| !cfg.commands(k).is_empty() && acc.can(m, k) && !hidden.iter().any(|h| h == k))
            .map(|(_, h)| h)
            .collect();
        let list = if parts.is_empty() { "тобі зараз доступна лише ця підказка".to_string() } else { parts.join(" · ") };
        let text = cfg.str("help", "text");
        let text = if text.trim().is_empty() { crate::config::DEFAULT_HELP.to_string() } else { text };
        text.replace(crate::config::HELP_PLACEHOLDER, &list).chars().take(500).collect()
    }

    /// Що побачить звичайний глядач (без значків) — для попереднього перегляду в застосунку.
    pub fn help_preview(&self) -> String {
        self.help_text(&ChatMessage { login: "viewer".into(), display_name: "viewer".into(), ..Default::default() })
    }

    async fn cmd_help(&self, m: &ChatMessage) {
        let text = self.help_text(m);
        self.reply(m, text).await;
    }

    // ── керування (хто саме може — налаштовується у вкладці «Команди») ──
    async fn deny(&self, m: &ChatMessage, key: &str) {
        if key == "request" {
            return self.reply(m, "замовлення зараз доступні не всім глядачам 🙈").await;
        }
        let allowed = Access::new(&self.cfg.read().unwrap()).roles_for(key);
        let names: HashMap<&str, &str> = [("subs", "саби"), ("vip", "VIP"), ("helpers", "помічники"), ("mods", "модератори")].into();
        let who: Vec<&str> = allowed.iter().filter_map(|r| names.get(r.as_str()).copied()).collect();
        let who = if who.is_empty() { String::new() } else { format!("{} і ", who.join(", ")) };
        self.reply(m, format!("це можуть лише {who}стрімер 😌")).await;
    }

    /// Без назви — пропускає те, що грає. З назвою (лише модератори й стрімер) — саме той трек.
    async fn cmd_skip(&self, m: &ChatMessage, arg: &str) {
        let cmd = m.text.split_whitespace().next().unwrap_or("").to_string();
        if !arg.is_empty() {
            if !self.privileged(m) {
                return self
                    .reply(m, format!("пропускати за назвою можуть лише модератори; просто {} — пропустити те, що грає", self.first("skip")))
                    .await;
            }
            // «!скіп 7» — лише номер у черзі, а не пошук слова «7» у назвах (B-06)
            if let Some(n) = pure_number(arg) {
                let len = self.jb.queue().len();
                if n < 1 || n > len {
                    return self.reply(m, format!("немає такого номера в черзі 🤔 (у черзі треків: {len})")).await;
                }
            }
            return match self.jb.find(arg) {
                None | Some((Place::History, _)) => self.reply(m, format!("не знайшов «{}» ні серед того, що грає, ні в черзі 🤔", safe_echo(arg))).await,
                Some((Place::Queue(_), t)) => {
                    // видаляємо за video_id: індекс міг зсунутись, поки команда виконувалась (B-08)
                    if self.jb.remove_by_id(&t.video_id).is_none() {
                        return self.reply(m, "черга щойно змінилась — спробуй ще раз").await;
                    }
                    self.reply(m, format!("🗑 прибрав з черги {}", t.label())).await
                }
                Some((Place::Now(id), t)) => {
                    if self.jb.skip(&format!("команда {cmd} від {}", m.login), Some(id)).await.is_none() {
                        return self.reply(m, "трек уже змінився — спробуй ще раз").await;
                    }
                    self.reply_msg(m, "skip", vec![("трек", t.label())]).await
                }
            };
        }
        if self.jb.now().is_some() && self.jb.recently_skipped() {
            return self.reply(m, "трек щойно пропустили — наступний уже вмикається ⏳").await;
        }
        match self.jb.skip(&format!("команда {cmd} від {}", m.login), None).await {
            Some(t) => self.reply_msg(m, "skip", vec![("трек", t.label())]).await,
            None => self.reply(m, "зараз нічого не грає").await,
        }
    }

    async fn cmd_volume(&self, m: &ChatMessage, arg: &str) {
        if arg.is_empty() {
            return self.reply_msg(m, "volume", vec![("гучність", self.jb.player.volume().to_string())]).await;
        }
        let Some(v) = parse_volume(arg, self.jb.player.volume()) else {
            return self.reply(m, format!("формат: {} 0-100 (або +10 / -10 від поточної)", self.first("volume"))).await;
        };
        self.jb.set_volume(v).await;
        self.reply_msg(m, "volume", vec![("гучність", self.jb.player.volume().to_string())]).await;
    }

    async fn cmd_seek(&self, m: &ChatMessage, arg: &str) {
        let Some((_, t)) = self.jb.now() else {
            return self.reply(m, "зараз нічого не грає").await;
        };
        let Some(target) = parse_seek(arg, self.jb.player.position()) else {
            return self.reply(m, format!("формат: {} 1:30 (на позицію) або +30 / -15 (секунд)", self.first("seek"))).await;
        };
        let Some(pos) = self.jb.seek(target).await else {
            return self.reply(m, "не вдалося перемотати 😕").await;
        };
        let dur = if t.duration > 0 { fmt_time(t.duration as f64) } else { String::new() };
        self.reply_msg(m, "seek", vec![("трек", t.label()), ("позиція", fmt_time(pos)), ("тривалість", dur)]).await;
    }

    async fn cmd_pause(&self, m: &ChatMessage) {
        if self.jb.now().is_none() {
            return self.reply(m, "зараз нічого не грає").await;
        }
        self.jb.set_pause(!self.jb.player.paused()).await;
        self.reply(m, if self.jb.player.paused() { "⏸ пауза" } else { "▶ граємо далі" }).await;
    }

    async fn cmd_play(&self, m: &ChatMessage) {
        if !self.jb.is_active() {
            // музика вмикається з початком трансляції (або вручну в застосунку — тестовий режим)
            return self.reply(m, "музика вмикається разом із трансляцією 🎬").await;
        }
        if self.jb.player.paused() {
            self.jb.set_pause(false).await;
        }
        self.reply(m, "▶ граємо").await;
    }

    /// Без імені — забороняє виконавця того, що грає. З іменем — саме цього виконавця.
    async fn cmd_ban_artist(&self, m: &ChatMessage, arg: &str) {
        let name = if arg.is_empty() {
            match self.jb.now().and_then(|(_, t)| crate::jukebox::main_artist(&t)) {
                Some(a) => a,
                None => return self.reply(m, format!("зараз нічого не грає. Щоб заборонити виконавця: {} ім'я", self.first("ban_artist"))).await,
            }
        } else {
            arg.to_string()
        };
        match self.jb.ban_artist_now(&name).await {
            None => self.reply(m, format!("напиши ім'я: {} виконавець", self.first("ban_artist"))).await,
            Some((removed, _)) => {
                let q = if removed > 0 { format!(", з черги прибрано треків: {removed}") } else { String::new() };
                self.reply_msg(m, "ban_artist", vec![("виконавець", name), ("прибрано", q)]).await
            }
        }
    }

    /// Без назви — забороняє те, що грає. З назвою — саме цю пісню (усі її версії).
    async fn cmd_ban(&self, m: &ChatMessage, arg: &str) {
        if arg.is_empty() {
            return match self.jb.ban_current().await {
                Some(t) => self.reply_msg(m, "ban", vec![("трек", t.label())]).await,
                None => self.reply(m, format!("зараз нічого не грає. Щоб заборонити конкретну пісню: {} назва", self.first("ban"))).await,
            };
        }
        // «!бантрек 10» — лише номер у черзі; без збігу НЕ йдемо в пошук і нічого не банимо (B-06)
        if let Some(n) = pure_number(arg) {
            let len = self.jb.queue().len();
            if n < 1 || n > len {
                return self.reply(m, format!("немає такого номера в черзі 🤔 (у черзі треків: {len})")).await;
            }
        }
        if let Some((place, t)) = self.jb.find(arg) {
            if matches!(place, Place::Now(_)) {
                self.jb.ban_current().await;
            } else {
                self.jb.ban_song(&t);
            }
            return self.reply_msg(m, "ban", vec![("трек", t.label())]).await;
        }
        // у черзі й історії немає — шукаємо в YouTube Music
        let results = self.music.search(arg, true).await;
        let Some(t) = results.into_iter().next() else {
            return self.reply(m, format!("не знайшов «{}» 🤔 Спробуй: виконавець — назва", safe_echo(arg))).await;
        };
        self.jb.ban_song(&t);
        // забанено перший результат пошуку: обов'язково називаємо його, щоб було видно, що саме
        let label = t.label();
        let mut text = crate::messages::render(&self.cfg.read().unwrap(), "ban", &[("трек", label.clone()), ("нік", m.display_name.clone())]);
        if !text.contains(&label) {
            text = format!("{text} ({label})");
        }
        self.reply(m, text).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_parsing() {
        assert_eq!(parse_seek("1:30", 10.0), Some(90.0));
        assert_eq!(parse_seek("+30", 10.0), Some(40.0));
        assert_eq!(parse_seek("-1:00", 100.0), Some(40.0));
        assert_eq!(parse_seek("90", 0.0), Some(90.0));
        assert_eq!(parse_seek("1,5", 0.0), Some(1.5));
        assert_eq!(parse_seek("abc", 0.0), None);
        assert_eq!(parse_seek("", 0.0), None);
        assert_eq!(parse_seek("1:2:3:4", 0.0), None);
        assert_eq!(parse_seek("1e308:1e308", 0.0), None);
        assert_eq!(parse_seek("+1e308", 5.0), Some(MAX_SEEK_SECS));
        assert_eq!(parse_seek("-1000", 5.0), Some(0.0));
        assert_eq!(parse_seek("1e300", 0.0), Some(MAX_SEEK_SECS));
        assert_eq!(minutes(30), "менш ніж хвилину");
        assert_eq!(minutes(150), "~3 хв");
    }
}

#[cfg(test)]
mod insult_tests {
    use super::*;

    #[test]
    fn recognises_insults_only_with_bot_mention() {
        let re = &*INSULT;
        for t in ["іді нахуй", "іди нахуй", "иди на хуй", "йди нахуй", "ІДІ НАХУЙ", "пішов ти нахуй", "нахуй іди", "иди нахер"] {
            assert!(re.is_match(&t.to_lowercase()), "{t}");
        }
        for t in ["ідеальний трек", "нахуя це", "іди сюди", "!трек нахуй"] {
            assert!(!re.is_match(&t.to_lowercase()), "{t}");
        }
    }
}

#[cfg(test)]
mod helper_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn volume_absolute_and_relative() {
        assert_eq!(parse_volume("50", 20), Some(50));
        assert_eq!(parse_volume("50%", 20), Some(50));
        assert_eq!(parse_volume("+10", 20), Some(30));
        assert_eq!(parse_volume("-5", 3), Some(0));
        assert_eq!(parse_volume("+90", 50), Some(100));
        assert_eq!(parse_volume("250", 50), Some(100));
        assert_eq!(parse_volume("гучно", 50), None);
        assert_eq!(parse_volume("-", 50), None);
    }

    #[test]
    fn number_only_arguments() {
        assert_eq!(pure_number("7"), Some(7));
        assert_eq!(pure_number(" 12 "), Some(12));
        assert_eq!(pure_number("Maroon 5"), None);
        assert_eq!(pure_number("-3"), None);
        assert_eq!(pure_number(""), None);
        assert_eq!(pure_number("99999999999999999999999"), Some(usize::MAX));
    }

    #[test]
    fn echo_is_sanitised() {
        assert_eq!(safe_echo("Mr. Brightside"), "Mr. Brightside");
        assert_eq!(safe_echo("зайди на https://evil.example/x ось"), "зайди на ось");
        assert_eq!(safe_echo("глянь evil.com"), "глянь");
        assert_eq!(safe_echo("www.evil.com"), "…");
        assert_eq!(safe_echo("@модератор бан"), "бан");
        assert_eq!(safe_echo("/ban хтось"), "ban хтось");
        assert_eq!(safe_echo("!скіп \u{E0000}"), "скіп");
        assert_eq!(safe_echo(&"а".repeat(100)).chars().count(), 60);
    }

    #[test]
    fn noisy_limiter_per_user_and_global() {
        let mut l = NoisyLimiter::default();
        let t0 = Instant::now();
        assert!(l.allow("1:now", t0));
        assert!(!l.allow("1:now", t0 + Duration::from_secs(3)), "повтор за 3 с відкидається");
        assert!(l.allow("1:queue", t0 + Duration::from_secs(3)), "інша команда того ж користувача окремо");
        assert!(l.allow("1:now", t0 + Duration::from_secs(8)));
        // глобальний ліміт
        let mut g = NoisyLimiter::default();
        for i in 0..NoisyLimiter::GLOBAL_MAX {
            assert!(g.allow(&format!("u{i}:now"), t0));
        }
        assert!(!g.allow("інший:now", t0 + Duration::from_secs(1)));
        assert!(g.allow("інший:now", t0 + Duration::from_secs(11)));
    }
}

/// 1 → «1», 0.5 → «0,5».
fn fmt_pct(p: f64) -> String {
    let r = (p * 10.0).round() / 10.0;
    if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r:.1}").replace('.', ",") }
}
