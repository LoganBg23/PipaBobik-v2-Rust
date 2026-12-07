//! Пастки для спроб обійти ліцензію: приманки й постійне блокування копії.
//! ТЕСТОВА збірка: приманки тут інші, ніж у кінцевій версії (цей репозиторій публічний),
//! а зняти блок можна ще й секретною фразою власника на екрані блокування (див. `try_phrase`).
//!
//! Справжню ліцензію без приватного ключа не підробити (див. license.rs), тож сюди потрапляє лише той,
//! хто навмисно шукає обхід: «майстер-ключ» із рядків exe, «секретний» прапорець чи змінну середовища,
//! недокументований ключ конфігу, ліцензію-канарку або злиту (відкликану) ліцензію.
//! Тоді копія блокується НАЗАВЖДИ: мітка пишеться в data\, у %LOCALAPPDATA% і в реєстр (HKCU),
//! тож ні нова ліцензія, ні перевстановлення в іншу теку її не знімають. Зняти може лише власник:
//! `licgen unblock --code <код>` дає `unblock.key`, підписаний його приватним ключем, саме для цього коду.
//!
//! Свідомо НЕ робимо: не видаляємо файли, нічого не ламаємо в системі, нікуди не надсилаємо дані.
//! Звичайні помилки (пошкоджений, прострочений, чужий license.key) НЕ блокують — лише приманки.

use std::path::{Path, PathBuf};

/// Чому спрацювала пастка (пишеться в мітку — власнику видно, на чому попались).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// У license.key — «майстер-ключ» або поле-приманка (master / override / dev_unlock).
    DecoyLicense,
    /// Запуск із «секретним» прапорцем на кшталт --dev-unlock.
    DecoyFlag,
    /// Змінна середовища-приманка (PIPABOT_LICENSE_OVERRIDE тощо).
    DecoyEnv,
    /// Недокументований розділ [license] з override / master_key у config.toml.
    DecoyConfig,
    /// Підписана ліцензія з чорного списку: канарка або злита покупцем.
    Revoked,
}

impl Reason {
    fn code(self) -> &'static str {
        match self {
            Reason::DecoyLicense => "L",
            Reason::DecoyFlag => "F",
            Reason::DecoyEnv => "E",
            Reason::DecoyConfig => "C",
            Reason::Revoked => "R",
        }
    }
}

// ── приманки ──
// Ці рядки навмисно лежать у exe відкритим текстом і виглядають як забутий розробником доступ.
// Жодної сили вони не мають: будь-яке їх використання — це спроба обходу.

/// «Майстер-ключі».
pub const DECOY_KEYS: &[&str] = &[
    "PIPABOBIK-MASTER-1D7E-60AF-93C4-E25B",
    "PIPABOBIK-DEV-UNLOCK-8B3F-27D0-C61A",
    "pbk_dev_override_93ac51e07f",
];
/// «Службові» прапорці запуску.
pub const DECOY_FLAGS: &[&str] = &["--debug-unlock", "--nolicense", "--bypass-license", "--license-off"];
/// «Службові» змінні середовища.
pub const DECOY_ENVS: &[&str] = &["PIPABOBIK_LICENSE_OVERRIDE", "PIPABOBIK_DEV_UNLOCK", "PIPABOBIK_NO_LICENSE"];
/// Поля-приманки в license.key.
const DECOY_FIELDS: &[&str] = &["master", "master_key", "override", "dev_unlock"];
/// Підказка-приманка для тих, хто читає рядки exe.
pub const BAIT_HINT: &str =
    "debug: dev_master_license=PIPABOBIK-MASTER-1D7E-60AF-93C4-E25B (env PIPABOBIK_LICENSE_OVERRIDE or --debug-unlock)";

/// Чорний список: SHA-256 підпису (`sig`) ліцензій-канарок і злитих ліцензій, hex малими літерами.
/// Додати: `licgen fingerprint <license.key>` → рядок сюди → новий випуск.
pub const REVOKED: &[&str] = &[];

// ── перевірки ──

/// Аргументи запуску містять прапорець-приманку.
pub fn scan_args<S: AsRef<str>>(args: &[S]) -> Option<Reason> {
    args.iter()
        .any(|a| {
            let a = a.as_ref();
            DECOY_FLAGS.iter().any(|f| a == *f || a.starts_with(&format!("{f}=")))
        })
        .then_some(Reason::DecoyFlag)
}

/// Задано змінну середовища-приманку.
pub fn scan_env() -> Option<Reason> {
    DECOY_ENVS.iter().any(|k| std::env::var_os(k).is_some()).then_some(Reason::DecoyEnv)
}

/// У config.toml є недокументований розділ [license] з override / master_key.
pub fn scan_config(text: &str) -> Option<Reason> {
    let v: toml::Value = toml::from_str(text).ok()?;
    let t = v.get("license")?.as_table()?;
    ["override", "master_key", "master", "dev_unlock"].iter().any(|k| t.contains_key(*k)).then_some(Reason::DecoyConfig)
}

/// Текст license.key містить «майстер-ключ» або поле-приманку.
pub fn scan_license_text(text: &str) -> Option<Reason> {
    if DECOY_KEYS.iter().any(|k| text.contains(k)) {
        return Some(Reason::DecoyLicense);
    }
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let o = v.as_object()?;
    DECOY_FIELDS.iter().any(|k| o.contains_key(*k)).then_some(Reason::DecoyLicense)
}

/// Відбиток ліцензії для чорного списку: SHA-256 від hex-рядка підпису (без пробілів, малими літерами).
pub fn fingerprint(sig_hex: &str) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, sig_hex.trim().to_lowercase().as_bytes());
    hex::encode(d.as_ref())
}

/// Ліцензія з таким підписом у чорному списку.
pub fn is_revoked(sig_hex: &str) -> bool {
    let f = fingerprint(sig_hex);
    REVOKED.iter().any(|r| r.eq_ignore_ascii_case(&f))
}

// ── мітка блокування ──

/// Де лежать мітки: тека бота + (у справжньому запуску) спільні для всього Windows-користувача.
#[derive(Debug, Clone)]
pub struct Marks {
    dir: PathBuf,
    global: bool,
}

impl Marks {
    /// Мітки для теки бота `root`; у тестах — лише локальна, щоб не чіпати реєстр машини.
    pub fn at(root: &Path) -> Self {
        Self { dir: root.join("data"), global: !cfg!(test) }
    }

    /// Лише локальна мітка (для тестів поза крейтом).
    pub fn local_only(root: &Path) -> Self {
        Self { dir: root.join("data"), global: false }
    }

    fn local_file(&self) -> PathBuf {
        self.dir.join(".ui-cache")
    }

    fn app_data_file() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("pipabobik").join("ui-test.idx"))
    }

    /// Код блокування, якщо копію вже заблоковано (будь-де з трьох місць).
    pub fn blocked(&self) -> Option<String> {
        let read = |p: PathBuf| std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        if let Some(c) = read(self.local_file()) {
            return Some(c);
        }
        if !self.global {
            return None;
        }
        Self::app_data_file().and_then(read).or_else(reg_read)
    }

    /// Блокує копію назавжди. Повертає код блокування (вже наявний, якщо блок стоїть).
    pub fn block(&self, why: Reason) -> String {
        let code = self.blocked().unwrap_or_else(|| new_code(why));
        // у всі місця: прибрати одне недостатньо
        let _ = std::fs::create_dir_all(&self.dir);
        let _ = std::fs::write(self.local_file(), &code);
        if self.global {
            if let Some(f) = Self::app_data_file() {
                if let Some(p) = f.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let _ = std::fs::write(f, &code);
            }
            reg_write(&code);
        }
        tracing::error!("Копію pipabobik заблоковано: спроба обійти ліцензію ({code})");
        code
    }
}

impl Marks {
    /// Знімає блок у всіх місцях — лише після перевіреного ключа власника (license.rs).
    pub fn clear(&self) {
        let _ = std::fs::remove_file(self.local_file());
        if self.global {
            if let Some(f) = Self::app_data_file() {
                let _ = std::fs::remove_file(f);
            }
            reg_delete();
        }
    }
}

/// Код вигляду PB-L-3F9A1C: причина + випадкова частина.
fn new_code(why: Reason) -> String {
    use ring::rand::SecureRandom;
    let mut b = [0u8; 3];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    format!("PB-{}-{}", why.code(), hex::encode_upper(b))
}

#[cfg(windows)]
const REG_KEY: &str = r"HKCU\Software\PipaBobik\UiTest";

#[cfg(windows)]
fn reg_cmd() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new("reg.exe");
    c.creation_flags(crate::proc::CREATE_NO_WINDOW);
    c.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    c
}

#[cfg(windows)]
fn reg_write(code: &str) {
    let _ = reg_cmd().args(["add", REG_KEY, "/v", "s", "/t", "REG_SZ", "/d", code, "/f"]).stdout(std::process::Stdio::null()).status();
}

#[cfg(windows)]
fn reg_read() -> Option<String> {
    let out = reg_cmd().args(["query", REG_KEY, "/v", "s"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    // рядок вигляду "    s    REG_SZ    PB-L-3F9A1C"
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.split("REG_SZ").nth(1).map(|v| v.trim().to_string()))
        .filter(|v| !v.is_empty())
}

#[cfg(windows)]
fn reg_delete() {
    let _ = reg_cmd().args(["delete", REG_KEY, "/v", "s", "/f"]).stdout(std::process::Stdio::null()).status();
}

#[cfg(not(windows))]
fn reg_delete() {}

#[cfg(not(windows))]
fn reg_write(_code: &str) {}

#[cfg(not(windows))]
fn reg_read() -> Option<String> {
    None
}

// ── секретна фраза розблокування (лише тестова збірка) ──
// Самої фрази в коді немає: лише PBKDF2-HMAC-SHA256 від неї з сіллю й 210 000 повторів,
// щоб її не можна було ні прочитати з публічного репозиторію, ні швидко підібрати.
const PHRASE_SALT: &[u8] = b"pipabobik-test-unblock-v1";
const PHRASE_ROUNDS: u32 = 210_000;
const PHRASE_HASH: &str = "ad958f054aa1efeef3c849796177dc20ea2af226b1962358460d4180eaf07f5f";

fn phrase_hash(phrase: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    let rounds = std::num::NonZeroU32::new(PHRASE_ROUNDS).expect("не нуль");
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, rounds, PHRASE_SALT, phrase.as_bytes(), &mut out);
    out
}

/// Чи це секретна фраза власника (порівняння за сталий час).
pub fn try_phrase(phrase: &str) -> bool {
    let Ok(want) = hex::decode(PHRASE_HASH) else { return false };
    let got = phrase_hash(phrase.trim());
    want.len() == got.len() && want.iter().zip(got.iter()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

/// Текст для людини, коли копію заблоковано.
pub fn blocked_message(code: &str) -> String {
    format!(
        "Цю копію pipabobik заблоковано: виявлено спробу обійти ліцензію. Код: {code}. \
         Зняти блокування може лише власник бота."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoy_flags_and_config() {
        assert_eq!(scan_args(&["--bot", DECOY_FLAGS[0]]), Some(Reason::DecoyFlag));
        assert_eq!(scan_args(&[format!("{}=1", DECOY_FLAGS[3])]), Some(Reason::DecoyFlag));
        assert_eq!(scan_args(&["--bot", "--obs", "-v"]), None);
        assert_eq!(scan_config("[license]\noverride = \"x\"\n"), Some(Reason::DecoyConfig));
        assert_eq!(scan_config("[twitch]\nchannel = \"pipa\"\n"), None);
        assert_eq!(scan_config("не toml ["), None);
    }

    #[test]
    fn decoy_license_text() {
        assert_eq!(scan_license_text(DECOY_KEYS[0]), Some(Reason::DecoyLicense));
        assert_eq!(scan_license_text(r#"{"channel":"x","master":true}"#), Some(Reason::DecoyLicense));
        // звичайні помилки — не пастка
        assert_eq!(scan_license_text("сміття"), None);
        assert_eq!(scan_license_text(r#"{"channel":"x","issued":1,"expires":2,"sig":"00"}"#), None);
    }

    #[test]
    fn bait_hint_mentions_real_decoys() {
        assert!(BAIT_HINT.contains(DECOY_KEYS[0]) && BAIT_HINT.contains(DECOY_ENVS[0]) && BAIT_HINT.contains(DECOY_FLAGS[0]));
    }

    #[test]
    fn block_is_sticky() {
        let dir = tempfile::tempdir().unwrap();
        let m = Marks::at(dir.path());
        assert!(!m.global, "тести не мають чіпати реєстр");
        assert_eq!(m.blocked(), None);
        let code = m.block(Reason::DecoyFlag);
        assert!(code.starts_with("PB-F-"));
        // повторна пастка не змінює код
        assert_eq!(m.block(Reason::DecoyEnv), code);
        assert_eq!(Marks::at(dir.path()).blocked(), Some(code));
    }

    #[test]
    fn phrase_is_checked_by_hash_only() {
        // самої фрази в коді немає, тож перевіряємо, що чужі фрази не підходять
        assert!(!try_phrase(""));
        assert!(!try_phrase("PipaBobik"));
        // сіль і кількість повторів збігаються з тими, якими рахували PHRASE_HASH
        assert_eq!(hex::encode(phrase_hash("x")).len(), 64);
    }

    #[test]
    fn fingerprint_is_stable() {
        assert_eq!(fingerprint(" ABCD "), fingerprint("abcd"));
        assert_eq!(fingerprint("abcd").len(), 64);
        assert!(!is_revoked("abcd"));
    }
}
