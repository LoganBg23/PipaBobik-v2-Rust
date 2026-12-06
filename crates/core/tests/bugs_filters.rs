//! Тести, що мають падати через знахідки з docs/BUGS.md (фільтр російської музики, розбір відповідей YouTube Music).
//! Код проєкту не виправлено: тест зелений лише після виправлення.

use pipabobik_core::rufilter::{russian_language, split_artists, RuFilter};

fn filter() -> (RuFilter, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let f = RuFilter::new(dir.path().join("artist_country.json"), &[], reqwest::Client::new());
    (f, dir)
}

/// B-16 (а): `\bfeat` без межі справа ріже слово «featuring» на «feat» + «uring».
#[test]
fn b16_split_artists_handles_featuring() {
    assert_eq!(split_artists("Artist featuring Other"), vec!["Artist", "Other"]);
}

/// B-16 (а): те саме для слів, що лише починаються на «ft»/«feat».
#[test]
fn b16_split_artists_does_not_cut_words_starting_with_feat() {
    assert_eq!(split_artists("Feather Band"), vec!["Feather Band"]);
}

/// B-16 (б): `×`, `/`, `;`, `|` не розділяють співавторів.
#[test]
fn b16_split_artists_handles_cross_and_slash() {
    assert_eq!(split_artists("Kizaru × Big Baby Tape"), vec!["Kizaru", "Big Baby Tape"]);
    assert_eq!(split_artists("A / B"), vec!["A", "B"]);
    assert_eq!(split_artists("A; B"), vec!["A", "B"]);
    assert_eq!(split_artists("A | B"), vec!["A", "B"]);
}

/// M-10: болгарська `ъ` позначається як російська мова.
#[test]
fn m10_bulgarian_text_is_not_russian() {
    assert!(!russian_language("Българско момиче"), "«ъ» є в кожному болгарському тексті");
}

/// M-10: слово «она» є і в сербській/болгарській/македонській.
#[test]
fn m10_single_shared_slavic_word_is_not_enough() {
    assert!(!russian_language("Она"), "одне слово зі спільної слов'янської лексики не доводить російську мову");
}

/// M-11: запис `t.a.t.u.` у списку ніколи не збігається, бо `norm()` обрізає крапки, а список не нормалізовано.
#[tokio::test]
async fn m11_artist_with_trailing_dots_matches_list() {
    let (f, _dir) = filter();
    assert!(f.quick_check("Нас не догонят", "t.A.T.u.", "").is_some(), "t.A.T.u. є у списку RU_ARTISTS, але не розпізнається");
}

/// M-12: «feat. <російський виконавець>» лише в назві треку не перевіряється.
#[tokio::test]
async fn m12_featured_russian_artist_in_title_is_detected() {
    let (f, _dir) = filter();
    assert!(f.quick_check("Pidzemka (feat. Баста)", "Ukrainian Band", "").is_some(), "співавтор «Баста» у назві треку має ловитися фільтром");
}
