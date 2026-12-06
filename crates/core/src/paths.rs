//! Де лежать файли бота: папка з PipaBobik.exe, data/, config.toml.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Кеш кореня: (значення PIPABOBIK_ROOT, з яким його обчислено; корінь).
/// У продакшені змінна не змінюється, тож корінь рахується один раз. Тести можуть міняти змінну
/// між запусками: тоді корінь перераховується (старе значення «витікає», це кілька байтів).
static CACHE: Mutex<Option<(Option<OsString>, &'static Path)>> = Mutex::new(None);

fn find_root() -> PathBuf {
    if let Some(p) = std::env::var_os("PIPABOBIK_ROOT") {
        if !p.is_empty() {
            let p = PathBuf::from(p);
            // відносний шлях прив'язуємо до поточної теки: бот при перезапуску змінює cwd
            return std::path::absolute(&p).unwrap_or(p);
        }
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    if let Some(d) = &exe_dir {
        let markers = ["config.toml", "config.example.toml", "obs"];
        if markers.iter().any(|m| d.join(m).exists()) {
            return d.clone();
        }
    }
    // запуск із cargo: target/debug → корінь проєкту (там, де config.toml)
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cwd.join("config.toml").exists() || cwd.join("config.example.toml").exists() {
        return cwd;
    }
    exe_dir.unwrap_or(cwd)
}

/// Корінь бота. Рахується один раз; перераховується лише якщо змінилась змінна PIPABOBIK_ROOT.
pub fn root() -> &'static Path {
    let env = std::env::var_os("PIPABOBIK_ROOT");
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((e, r)) = &*cache {
        if *e == env {
            return r;
        }
    }
    let r: &'static Path = Box::leak(find_root().into_boxed_path());
    *cache = Some((env, r));
    r
}

pub fn data_dir() -> PathBuf {
    root().join("data")
}
pub fn config_path() -> PathBuf {
    root().join("config.toml")
}
/// Сюди бот кладе yt-dlp.exe, якщо його немає в системі.
pub fn bin_dir() -> PathBuf {
    root().join("bin")
}
/// Позначка «бот перезапускається»: поки вона свіжа, вікно застосунку не закривається.
pub fn restart_mark() -> PathBuf {
    data_dir().join("restarting")
}

pub fn touch_restart_mark() {
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(restart_mark(), format!("{}", crate::track::now_secs()));
}

pub fn restarting() -> bool {
    std::fs::metadata(restart_mark())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|e| e.as_secs() < 60)
        .unwrap_or(false)
}

/// Шукає програму в PATH (на Windows — з .exe).
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) { vec![".exe".into(), ".cmd".into(), String::new()] } else { vec![String::new()] };
    for dir in std::env::split_paths(&path) {
        for ext in &exts {
            let p = dir.join(format!("{name}{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}
