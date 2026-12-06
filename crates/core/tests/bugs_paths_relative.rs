//! M-40 (docs/BUGS.md): відносний `PIPABOBIK_ROOT` не нормалізується.
//! Окремий файл = окремий процес: `paths::ROOT` обчислюється один раз на процес.

use pipabobik_core::paths;

/// Перезапуск бота виставляє cwd = ROOT і успадковує змінну середовища; відносне значення тоді вказує на іншу теку.
#[test]
fn m40_relative_root_is_made_absolute() {
    std::env::set_var("PIPABOBIK_ROOT", "scratch_relative_root");
    assert!(paths::root().is_absolute(), "ROOT має бути абсолютним, отримали {:?}", paths::root());
}
