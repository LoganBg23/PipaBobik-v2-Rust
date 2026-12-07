//! Ліцензія pipabobik: перевірка підписаного файлу `license.key` публічним ключем (Ed25519).
//!
//! Видає ліцензії окремий інструмент `licgen` ПРИВАТНИМ ключем, який лишається у власника бота
//! і в реліз не потрапляє (див. crates/licgen). Бот має лише ПУБЛІЧНИЙ ключ (нижче) і вміє тільки
//! перевіряти підпис — підробити чи продовжити ліцензію без приватного ключа неможливо.
//!
//! Чесно про межі: це зупиняє підробку й продовження ліцензії, а також роздачу чужого файлу
//! (він прив'язаний до каналу). Воно НЕ заважає тому, хто пропатчить сам `.exe`, щоб перескочити
//! перевірку — жоден локальний бінарник цього не вміє. Для цього потрібна перевірка на сервері.

use std::path::Path;

use ring::signature::{UnparsedPublicKey, ED25519};

/// Версія формату повідомлення під підписом. Має збігатися з `MESSAGE_VERSION` у crates/licgen.
const MESSAGE_VERSION: &str = "v1";

/// Публічний ключ видавця ліцензій. Приватна пара (`license_private.key`) лишається лише в licgen
/// у власника бота й НІКОЛИ не потрапляє в реліз. Новий ключ: `licgen keygen`, потім `licgen pubkey`.
/// ТЕСТОВА збірка: окрема тестова пара ключів (кінцева версія має свій ключ).
const PUBLIC_KEY: [u8; 32] = [
    0x6f, 0xa1, 0xf1, 0xcb, 0x5a, 0x14, 0xf8, 0x8b, 0xd3, 0xc3, 0x3d, 0xfe, 0xd9, 0xce, 0x3f, 0x3e,
    0x3a, 0xfa, 0xb4, 0xc1, 0x02, 0xf7, 0x78, 0x32, 0x63, 0xd0, 0x6c, 0x0c, 0xe5, 0xfe, 0x24, 0x06,
];

/// Назва файлу ліцензії поруч із PipaBobik.exe.
pub const LICENSE_FILE: &str = "license.key";
/// Ключ розблокування копії, заблокованої пасткою (видає лише власник: `licgen unblock --code …`).
pub const UNBLOCK_FILE: &str = "unblock.key";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct License {
    pub channel: String,
    pub name: String,
    pub issued: i64,
    pub expires: i64,
}

impl License {
    /// Дата завершення у вигляді `РРРР-ММ-ДД` (UTC).
    pub fn expires_date(&self) -> String {
        chrono::DateTime::from_timestamp(self.expires, 0).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseError {
    /// Файлу license.key немає поруч із ботом.
    Missing,
    /// Файл не читається / не JSON / бракує полів.
    Malformed(String),
    /// Підпис не збігається: файл підроблено або змінено.
    BadSignature,
    /// Ліцензію видано для іншого каналу.
    WrongChannel { licensed: String, actual: String },
    /// Термін дії минув (expires — коли саме).
    Expired(i64),
    /// Копію заблоковано назавжди за спробу обійти ліцензію (код блокування). Див. trap.rs.
    Blocked(String),
}

/// Нормалізує нік каналу так само, як licgen при видачі: без пробілів, без `#`, нижній регістр.
pub fn norm_channel(s: &str) -> String {
    s.trim().trim_start_matches('#').to_lowercase()
}

/// Повідомлення під підписом. Будь-яка зміна формату зламає всі наявні ліцензії — тому версія `v1`.
fn canonical(channel: &str, name: &str, issued: i64, expires: i64) -> String {
    format!("{MESSAGE_VERSION}|{channel}|{issued}|{expires}|{name}")
}

/// Повідомлення під підписом ключа розблокування. Префікс `unblock|` не дає використати
/// підпис ліцензії як ключ розблокування (і навпаки). Має збігатися з licgen.
fn unblock_message(code: &str) -> String {
    format!("unblock|{MESSAGE_VERSION}|{}", code.trim())
}

/// Чи підходить текст unblock.key до коду блокування `code` (підпис приватним ключем власника).
fn unblock_valid(pubkey: &[u8], text: &str, code: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return false };
    let (Some(c), Some(sig)) = (v["code"].as_str(), v["sig"].as_str()) else { return false };
    if c.trim() != code.trim() {
        return false;
    }
    let Ok(sig) = hex::decode(sig.trim()) else { return false };
    UnparsedPublicKey::new(&ED25519, pubkey).verify(unblock_message(code).as_bytes(), &sig).is_ok()
}

/// Перевіряє текст license.key публічним ключем `pubkey` (винесено, щоб тести підставляли свій ключ).
/// `channel` = Some — звіряємо канал; None — лише підпис і термін (поки майстер не ввів канал).
fn verify_against(pubkey: &[u8], text: &str, channel: Option<&str>, now: i64) -> Result<License, LicenseError> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| LicenseError::Malformed(e.to_string()))?;
    let field = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let lic = License {
        channel: field("channel").ok_or_else(|| LicenseError::Malformed("немає channel".into()))?,
        name: field("name").unwrap_or_default(),
        issued: v.get("issued").and_then(|x| x.as_i64()).ok_or_else(|| LicenseError::Malformed("немає issued".into()))?,
        expires: v.get("expires").and_then(|x| x.as_i64()).ok_or_else(|| LicenseError::Malformed("немає expires".into()))?,
    };
    let sig_hex = field("sig").ok_or_else(|| LicenseError::Malformed("немає sig".into()))?;
    let sig = hex::decode(sig_hex.trim()).map_err(|_| LicenseError::BadSignature)?;

    // підпис рахувався саме з цих полів — відновлюємо повідомлення й звіряємо
    let msg = canonical(&lic.channel, &lic.name, lic.issued, lic.expires);
    UnparsedPublicKey::new(&ED25519, pubkey).verify(msg.as_bytes(), &sig).map_err(|_| LicenseError::BadSignature)?;

    if let Some(ch) = channel {
        let actual = norm_channel(ch);
        if lic.channel != actual {
            return Err(LicenseError::WrongChannel { licensed: lic.channel, actual });
        }
    }
    if now >= lic.expires {
        return Err(LicenseError::Expired(lic.expires));
    }
    Ok(lic)
}

/// Перевіряє текст ліцензії вшитим публічним ключем. `channel`: Some — звіряти канал, None — пропустити.
pub fn verify_text(text: &str, channel: Option<&str>, now: i64) -> Result<License, LicenseError> {
    verify_against(&PUBLIC_KEY, text, channel, now)
}

/// Читає `license.key` з теки `dir` і перевіряє його для каналу `channel` на момент `now` (UNIX-час).
/// Спершу — пастки: блок уже стоїть, приманка в config.toml чи в самому license.key, відкликана ліцензія.
pub fn check_at(dir: &Path, channel: Option<&str>, now: i64) -> Result<License, LicenseError> {
    check_with(&crate::trap::Marks::at(dir), dir, channel, now)
}

fn check_with(marks: &crate::trap::Marks, dir: &Path, channel: Option<&str>, now: i64) -> Result<License, LicenseError> {
    check_with_key(&PUBLIC_KEY, marks, dir, channel, now)
}

fn check_with_key(
    pubkey: &[u8],
    marks: &crate::trap::Marks,
    dir: &Path,
    channel: Option<&str>,
    now: i64,
) -> Result<License, LicenseError> {
    use crate::trap;
    if let Some(code) = marks.blocked() {
        // власник видав ключ саме для цього коду — знімаємо блок (ключ одноразовий: код після нового блоку інший)
        let key = dir.join(UNBLOCK_FILE);
        if std::fs::read_to_string(&key).is_ok_and(|t| unblock_valid(pubkey, &t, &code)) {
            marks.clear();
            let _ = std::fs::remove_file(&key);
            tracing::warn!("Блокування {code} знято ключем власника");
        } else {
            return Err(LicenseError::Blocked(code));
        }
    }
    if let Some(r) = std::fs::read_to_string(dir.join("config.toml")).ok().and_then(|t| trap::scan_config(&t)) {
        return Err(LicenseError::Blocked(marks.block(r)));
    }
    let path = dir.join(LICENSE_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(LicenseError::Missing),
        Err(e) => return Err(LicenseError::Malformed(e.to_string())),
    };
    if let Some(r) = trap::scan_license_text(&text) {
        return Err(LicenseError::Blocked(marks.block(r)));
    }
    let lic = verify_against(pubkey, &text, channel, now);
    // відкликана (канарка чи злита) — лише якщо підпис справжній: чужий «сміттєвий» файл не блокує
    let signed = !matches!(lic, Err(LicenseError::BadSignature) | Err(LicenseError::Malformed(_)));
    if signed {
        let sig = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v["sig"].as_str().map(str::to_string));
        if sig.is_some_and(|s| trap::is_revoked(&s)) {
            return Err(LicenseError::Blocked(marks.block(trap::Reason::Revoked)));
        }
    }
    lic
}

/// Перевіряє ліцензію біля PipaBobik.exe. `channel`: Some(нік) коли канал уже налаштовано (звіряємо),
/// None — поки майстер не ввів канал (перевіряємо лише підпис і термін, щоб майстер був доступний).
pub fn check(channel: Option<&str>) -> Result<License, LicenseError> {
    let root = crate::paths::root();
    if let Some(r) = crate::trap::scan_env() {
        return Err(LicenseError::Blocked(crate::trap::Marks::at(root).block(r)));
    }
    check_at(root, channel, chrono::Utc::now().timestamp())
}

/// Текст для користувача українською — що саме не так і що робити.
pub fn error_message(e: &LicenseError) -> String {
    match e {
        LicenseError::Missing => format!(
            "Немає ліцензії. Покладіть файл {LICENSE_FILE} поруч із PipaBobik.exe. По ліцензію зверніться до власника бота."
        ),
        LicenseError::Malformed(m) => format!("Файл {LICENSE_FILE} пошкоджений ({m}). Попросіть новий у власника бота."),
        LicenseError::BadSignature => format!(
            "Підпис {LICENSE_FILE} недійсний — файл змінено або підроблено. Потрібна справжня ліцензія від власника бота."
        ),
        LicenseError::WrongChannel { licensed, actual } => format!(
            "Ліцензію видано для каналу «{licensed}», а в налаштуваннях канал «{actual}». Попросіть ліцензію саме для свого каналу."
        ),
        LicenseError::Blocked(code) => crate::trap::blocked_message(code),
        LicenseError::Expired(ts) => {
            let d = chrono::DateTime::from_timestamp(*ts, 0).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
            format!("Термін ліцензії минув {d}. Зверніться до власника бота, щоб продовжити.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    /// Створює тестову пару й підписаний license.key (як це робив би licgen).
    fn issue(channel: &str, name: &str, issued: i64, expires: i64) -> (Vec<u8>, String) {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let msg = canonical(channel, name, issued, expires);
        let sig = kp.sign(msg.as_bytes());
        let json = serde_json::json!({
            "v": 1, "channel": channel, "name": name,
            "issued": issued, "expires": expires, "sig": hex::encode(sig.as_ref()),
        });
        (kp.public_key().as_ref().to_vec(), json.to_string())
    }

    #[test]
    fn accepts_valid_and_normalizes_channel() {
        let (pk, lic) = issue("mystreamer", "Моя", 1000, 2000);
        let got = verify_against(&pk, &lic, Some("  #MyStreamer "), 1500).unwrap();
        assert_eq!(got.channel, "mystreamer");
        assert_eq!(got.expires, 2000);
    }

    #[test]
    fn none_channel_checks_only_signature_and_expiry() {
        // поки майстер не ввів канал: справжня й не прострочена ліцензія приймається, канал не звіряється
        let (pk, lic) = issue("someone", "n", 1000, 2000);
        assert!(verify_against(&pk, &lic, None, 1500).is_ok());
        assert_eq!(verify_against(&pk, &lic, None, 3000), Err(LicenseError::Expired(2000)));
    }

    #[test]
    fn decoys_block_forever_but_plain_errors_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        // звичайні помилки — без блокування
        std::fs::write(p.join(LICENSE_FILE), "не json").unwrap();
        assert!(matches!(check_at(p, None, 0), Err(LicenseError::Malformed(_))));
        std::fs::write(p.join(LICENSE_FILE), r#"{"channel":"x","issued":1,"expires":2,"sig":"00"}"#).unwrap();
        assert_eq!(check_at(p, None, 0), Err(LicenseError::BadSignature));
        // «майстер-ключ» — пастка
        std::fs::write(p.join(LICENSE_FILE), crate::trap::DECOY_KEYS[0]).unwrap();
        let Err(LicenseError::Blocked(code)) = check_at(p, None, 0) else { panic!("мала спрацювати пастка") };
        // і назавжди: навіть після прибирання приманки
        std::fs::remove_file(p.join(LICENSE_FILE)).unwrap();
        assert_eq!(check_at(p, None, 0), Err(LicenseError::Blocked(code.clone())));
        assert!(error_message(&LicenseError::Blocked(code.clone())).contains(&code));
    }

    #[test]
    fn owner_unblock_key_lifts_block_once() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let marks = crate::trap::Marks::at(p);
        let rng = SystemRandom::new();
        let kp = Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&rng).unwrap().as_ref()).unwrap();
        let pk = kp.public_key().as_ref().to_vec();
        let key_for = |code: &str| {
            let sig = kp.sign(unblock_message(code).as_bytes());
            serde_json::json!({"code": code, "sig": hex::encode(sig.as_ref())}).to_string()
        };
        let code = marks.block(crate::trap::Reason::DecoyFlag);
        // ключ для іншого коду чи підроблений — не знімає
        std::fs::write(p.join(UNBLOCK_FILE), key_for("PB-F-000000")).unwrap();
        assert_eq!(check_with_key(&pk, &marks, p, None, 0), Err(LicenseError::Blocked(code.clone())));
        let forged = key_for(&code).replace("\"sig\":\"", "\"sig\":\"00");
        std::fs::write(p.join(UNBLOCK_FILE), forged).unwrap();
        assert_eq!(check_with_key(&pk, &marks, p, None, 0), Err(LicenseError::Blocked(code.clone())));
        // підпис ЛІЦЕНЗІЇ як ключ розблокування не підходить
        let lic_sig = kp.sign(canonical("x", "", 0, 1).as_bytes());
        let wrong = serde_json::json!({"code": code, "sig": hex::encode(lic_sig.as_ref())}).to_string();
        std::fs::write(p.join(UNBLOCK_FILE), wrong).unwrap();
        assert_eq!(check_with_key(&pk, &marks, p, None, 0), Err(LicenseError::Blocked(code.clone())));
        // справжній ключ власника — блок знято, файл прибрано, далі звичайна перевірка ліцензії
        std::fs::write(p.join(UNBLOCK_FILE), key_for(&code)).unwrap();
        assert_eq!(check_with_key(&pk, &marks, p, None, 0), Err(LicenseError::Missing));
        assert!(!p.join(UNBLOCK_FILE).exists());
        assert_eq!(marks.blocked(), None);
        // новий блок — новий код, старий ключ уже не підійде
        let code2 = marks.block(crate::trap::Reason::DecoyEnv);
        assert_ne!(code2, code);
        std::fs::write(p.join(UNBLOCK_FILE), key_for(&code)).unwrap();
        assert_eq!(check_with_key(&pk, &marks, p, None, 0), Err(LicenseError::Blocked(code2)));
    }

    #[test]
    fn decoy_config_blocks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), "[license]\nmaster_key = \"abc\"\n").unwrap();
        assert!(matches!(check_at(dir.path(), None, 0), Err(LicenseError::Blocked(_))));
    }

    #[test]
    fn rejects_expired() {
        let (pk, lic) = issue("ch", "n", 1000, 2000);
        assert_eq!(verify_against(&pk, &lic, Some("ch"), 2000), Err(LicenseError::Expired(2000)));
        assert_eq!(verify_against(&pk, &lic, Some("ch"), 9999), Err(LicenseError::Expired(2000)));
    }

    #[test]
    fn rejects_wrong_channel() {
        let (pk, lic) = issue("ch", "n", 1000, 2000);
        assert!(matches!(verify_against(&pk, &lic, Some("other"), 1500), Err(LicenseError::WrongChannel { .. })));
    }

    #[test]
    fn rejects_tampered_fields() {
        let (pk, lic) = issue("ch", "n", 1000, 2000);
        // продовжуємо термін у тексті, не маючи приватного ключа — підпис більше не збігається
        let tampered = lic.replace("2000", "99999999999");
        assert_eq!(verify_against(&pk, &tampered, Some("ch"), 1500), Err(LicenseError::BadSignature));
    }

    #[test]
    fn rejects_other_key() {
        let (_pk, lic) = issue("ch", "n", 1000, 2000);
        let (other, _) = issue("ch", "n", 1000, 2000);
        assert_eq!(verify_against(&other, &lic, Some("ch"), 1500), Err(LicenseError::BadSignature));
    }

    #[test]
    fn missing_file() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(check_at(d.path(), Some("ch"), 1500), Err(LicenseError::Missing));
    }
}
