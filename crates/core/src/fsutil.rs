//! Безпечний запис файлів даних: тимчасовий файл → sync → rename, і копія зіпсованого файлу.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Унікальне ім'я тимчасового файлу поруч із `path` (pid + лічильник), щоб паралельні записи не зустрічались.
fn tmp_path(path: &Path) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().map(|s| s.to_os_string()).unwrap_or_default();
    name.push(format!(".{}.{n}.tmp", std::process::id()));
    path.with_file_name(name)
}

/// Записує файл «усе або нічого»: пише в тимчасовий файл, скидає його на диск і перейменовує поверх `path`.
/// При помилці тимчасовий файл прибирається, а старий `path` лишається як був.
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    let tmp = tmp_path(path);
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Зберігає копію пошкодженого файлу як `<ім'я>.bad`, щоб наступний запис не стер єдиний екземпляр.
/// true — копію зроблено.
pub fn quarantine(path: &Path) -> bool {
    let mut name = path.file_name().map(|s| s.to_os_string()).unwrap_or_default();
    name.push(".bad");
    std::fs::copy(path, path.with_file_name(name)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_replaces_and_leaves_no_tmp() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.json");
        atomic_write(&p, b"one").unwrap();
        atomic_write(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn quarantine_keeps_a_copy() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("q.json");
        std::fs::write(&p, "{broken").unwrap();
        assert!(quarantine(&p));
        assert_eq!(std::fs::read_to_string(d.path().join("q.json.bad")).unwrap(), "{broken");
    }
}
