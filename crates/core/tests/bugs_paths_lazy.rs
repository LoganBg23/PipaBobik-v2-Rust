//! B-21 (docs/BUGS.md): `paths::ROOT` це `Lazy`, тож `set_var("PIPABOBIK_ROOT")` у кожному тесті не діє.
//! Окремий файл = окремий процес.

use pipabobik_core::paths;

/// Інтеграційні тести ядра (tests/server.rs) вважають, що кожен тест працює у своїй теці, бо виставляє
/// `PIPABOBIK_ROOT`. Насправді корінь фіксується першим же зверненням до `paths`.
#[test]
fn b21_root_follows_the_environment_variable_set_by_each_test() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();

    std::env::set_var("PIPABOBIK_ROOT", a.path());
    let first = paths::root().to_path_buf();
    assert_eq!(first, a.path());

    std::env::set_var("PIPABOBIK_ROOT", b.path());
    assert_eq!(paths::root(), b.path(), "другий тест отримав теку першого: data/ ділиться між тестами");
}
