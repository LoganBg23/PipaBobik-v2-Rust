//! Встановлення з вікна (`PipaBobik.exe --install`): програвач mpv, Deno, yt-dlp через winget
//! і ярлики. Замінює чорне вікно консолі з install.bat.
//!
//! Кроки повідомляють про себе тими самими подіями, що й оновлення (`updater::Ev`),
//! тож вікно малює їх так само: кружечок, галочка, помилка.

use std::path::Path;
use std::time::Duration;

use crate::updater::Ev;
use crate::{license, music, player, proc, uninstall};

/// Скільки чекаємо на один пакет. winget ніколи не повинен висіти довше.
const WINGET_TIMEOUT: Duration = Duration::from_secs(600);

/// Назва ярлика на робочому столі.
pub const DESKTOP_SHORTCUT: &str = "pipabobik.lnk";
/// Ярлик ліцензійної збірки (pipabot): прибираємо, щоб на столі не було двох.
const OLD_DESKTOP_SHORTCUT: &str = "pipabot.lnk";

fn has_mpv() -> bool {
    player::find_mpv("").is_some()
}
fn has_deno() -> bool {
    music::find_deno().is_some()
}
fn has_ytdlp() -> bool {
    music::find_ytdlp().is_some()
}

/// Пакет, який ставить winget.
struct Package {
    key: &'static str,
    id: &'static str,
    title: &'static str,
    /// Чи вміє бот обійтися без нього (yt-dlp і Deno він завантажує сам, mpv — ні).
    needed: bool,
    present: fn() -> bool,
    /// Що сказати, якщо не вдалося.
    fallback: &'static str,
}

const PACKAGES: &[Package] = &[
    Package {
        key: "mpv",
        id: "shinchiro.mpv",
        title: "програвач mpv",
        needed: true,
        present: has_mpv,
        fallback: "Встановіть вручну: winget install -e --id shinchiro.mpv",
    },
    Package {
        key: "deno",
        id: "DenoLand.Deno",
        title: "Deno",
        needed: false,
        present: has_deno,
        fallback: "не страшно: pipabobik сам завантажить Deno при першому запуску",
    },
    Package {
        key: "ytdlp",
        id: "yt-dlp.yt-dlp",
        title: "yt-dlp",
        needed: false,
        present: has_ytdlp,
        fallback: "не страшно: pipabobik сам завантажить yt-dlp при першому запуску",
    },
];

/// Коди виходу winget, які означають «вже встановлено» (0x8A150061, 0x8A15002B).
fn winget_ok(code: Option<i32>) -> bool {
    matches!(code.map(|c| c as u32), Some(0 | 0x8A15_0061 | 0x8A15_002B))
}

/// `winget install` без вікна. Err — що сказати людині.
async fn winget_install(id: &str) -> Result<(), String> {
    let mut cmd = proc::hidden("winget");
    cmd.args(["install", "-e", "--id", id, "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    match tokio::time::timeout(WINGET_TIMEOUT, cmd.status()).await {
        Err(_) => Err("winget не відповідає понад 10 хвилин".into()),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Err("у Windows немає winget (Інсталятор додатків)".into()),
        Ok(Err(e)) => Err(format!("winget не запустився: {e}")),
        Ok(Ok(s)) if winget_ok(s.code()) => Ok(()),
        Ok(Ok(s)) => Err(format!("winget завершився з кодом {}", s.code().map(|c| format!("{:#X}", c as u32)).unwrap_or_else(|| "?".into()))),
    }
}

/// Скрипт: ярлик на робочому столі. Ярлик «pipabot» (ліцензійна збірка) прибираємо.
pub fn desktop_shortcut_script(exe: &Path, root: &Path) -> String {
    format!(
        r#"$ErrorActionPreference = 'SilentlyContinue'
$exe = {exe}
$desk = [Environment]::GetFolderPath('Desktop')
Remove-Item -Force (Join-Path $desk {old})
$s = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $desk {name}))
$s.TargetPath = $exe; $s.WorkingDirectory = {root}
$s.IconLocation = "$exe,0"; $s.Description = 'pipabobik — музика з чату Twitch'; $s.Save()
"#,
        exe = uninstall::ps_str(&exe.to_string_lossy()),
        root = uninstall::ps_str(&root.to_string_lossy()),
        name = uninstall::ps_str(DESKTOP_SHORTCUT),
        old = uninstall::ps_str(OLD_DESKTOP_SHORTCUT),
    )
}

/// Крок «Ліцензія»: стан для вікна, текст і чи ліцензія дійсна.
/// Канал під час встановлення ще не налаштовано, тож звіряємо лише підпис і термін.
fn license_step(root: &Path, now: i64) -> (&'static str, String, Result<(), String>) {
    match license::check_at(root, None, now) {
        Ok(l) => {
            let who = if l.channel.is_empty() { String::new() } else { format!(" (канал {})", l.channel) };
            ("done", format!("дійсна до {}{who}", l.expires_date()), Ok(()))
        }
        Err(license::LicenseError::Missing) => (
            "warn",
            format!("немає {} — покладіть його поруч із PipaBobik.exe", license::LICENSE_FILE),
            Err(license::error_message(&license::LicenseError::Missing)),
        ),
        Err(e) => {
            let msg = license::error_message(&e);
            ("fail", msg.clone(), Err(msg))
        }
    }
}

/// Ставить усе потрібне. true — усе гаразд (необов'язкове, що не вдалося, помилкою не вважається).
pub async fn run(exe: &Path, root: &Path, emit: impl Fn(Ev)) -> bool {
    // ліцензію перевіряємо першою, але програми ставимо в будь-якому разі:
    // людина покладе license.key пізніше, і все вже буде готове
    emit(Ev::Step("license", "active", "перевіряю license.key…".into()));
    let (state, text, lic) = license_step(root, chrono::Utc::now().timestamp());
    let lic_ok = lic.is_ok();
    emit(Ev::Step("license", state, text));

    let mut ok = true;
    for p in PACKAGES {
        if (p.present)() {
            emit(Ev::Step(p.key, "done", "уже встановлено".into()));
            continue;
        }
        emit(Ev::Step(p.key, "active", format!("встановлюю {} — це може тривати кілька хвилин", p.title)));
        match winget_install(p.id).await {
            Ok(()) => emit(Ev::Step(p.key, "done", "встановлено".into())),
            Err(e) if p.needed => {
                ok = false;
                emit(Ev::Step(p.key, "fail", format!("{e}. {}", p.fallback)));
            }
            Err(e) => emit(Ev::Step(p.key, "skip", format!("{e}; {}", p.fallback))),
        }
    }

    emit(Ev::Step("shortcut", "active", String::new()));
    let desktop = uninstall::run_powershell(&desktop_shortcut_script(exe, root));
    // меню «Пуск» і запис у «Параметри → Програми»
    let _ = tokio::task::spawn_blocking(uninstall::register_if_needed).await;
    emit(Ev::Step("shortcut", if desktop { "done" } else { "skip" }, if desktop { "ярлики створено".into() } else { "ярлик на столі не вдалося створити — запускайте pipabobik з папки".into() }));

    match (ok, lic) {
        (true, Ok(())) => emit(Ev::Done("Готово! Зараз відкриється pipabobik — там майстер налаштування.".into())),
        (true, Err(why)) => emit(Ev::Fail(format!("Програми встановлено, але pipabobik не запуститься без дійсної ліцензії. {why}"))),
        (false, lic) => {
            let extra = lic.err().map(|why| format!(" І ще: {why}")).unwrap_or_default();
            emit(Ev::Fail(format!("Програвач mpv не встановився, без нього музики не буде. Встановіть його й запустіть pipabobik знову.{extra}")))
        }
    }
    // застосунок відкриваємо лише тоді, коли він справді зможе працювати
    ok && lic_ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn already_installed_codes_are_success() {
        assert!(winget_ok(Some(0)));
        assert!(winget_ok(Some(0x8A15_0061_u32 as i32)));
        assert!(winget_ok(Some(0x8A15_002B_u32 as i32)));
        assert!(!winget_ok(Some(1)));
        assert!(!winget_ok(None));
    }

    #[test]
    fn license_step_states() {
        let dir = tempfile::tempdir().unwrap();
        let (st, text, r) = license_step(dir.path(), 0);
        assert_eq!(st, "warn");
        assert!(text.contains("license.key") && r.is_err());

        std::fs::write(dir.path().join(license::LICENSE_FILE), "не json").unwrap();
        let (st, _, r) = license_step(dir.path(), 0);
        assert_eq!(st, "fail");
        assert!(r.is_err());

        // правильна структура, але підпис не від нашого ключа — підробка
        let fake = r#"{"channel":"pipa","name":"","issued":0,"expires":4102444800,"sig":"00"}"#;
        std::fs::write(dir.path().join(license::LICENSE_FILE), fake).unwrap();
        let (st, text, r) = license_step(dir.path(), 0);
        assert_eq!(st, "fail");
        assert!(text.contains("підроблено"), "{text}");
        assert!(r.is_err());
    }

    #[test]
    fn desktop_script_quotes_paths() {
        let s = desktop_shortcut_script(Path::new(r"C:\Pipa's\PipaBobik.exe"), Path::new(r"C:\Pipa's"));
        assert!(s.contains(r"$exe = 'C:\Pipa''s\PipaBobik.exe'"), "{s}");
        assert!(s.contains("'pipabobik.lnk'") && s.contains("'pipabot.lnk'"));
    }
}
