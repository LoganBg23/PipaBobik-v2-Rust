//! Тести, що мають падати через знахідки з docs/BUGS.md (чат, команди, правила черги).
//! Кожен тест названо за ID знахідки. Код проєкту не виправлено: тест зелений лише після виправлення.

mod common;

use common::{jukebox, jukebox_with, track};
use pipabobik_core::commands::parse_seek;
use pipabobik_core::config::Config;
use pipabobik_core::twitch::ChatMessage;
use serde_json::json;

fn chat_event(text: &str, parent: Option<&str>) -> serde_json::Value {
    let mut ev = json!({
        "message_id": "m1",
        "chatter_user_id": "42",
        "chatter_user_login": "viewer",
        "chatter_user_name": "Viewer",
        "message": {"text": text},
        "badges": [],
    });
    if let Some(p) = parent {
        ev["reply"] = json!({"parent_user_login": p});
    }
    ev
}

/// B-01: «K» (Kelvin sign, U+212A) у нижньому регістрі стає ASCII `k`: збіг префікса є, а зріз по байтах
/// оригіналу потрапляє всередину символу й панікує.
#[test]
fn b01_from_event_does_not_panic_on_case_folding_prefix() {
    let ev = chat_event("@bob\u{212A} !трек щось", Some("bobk"));
    let m = ChatMessage::from_event(&ev);
    assert!(m.text.contains("!трек"), "команда після @-префікса має зберегтися, а не вбити задачу чату: {:?}", m.text);
}

/// B-07: Chatterino/7TV додають до повторного повідомлення невидимий U+E0000; після trim аргумент не порожній.
#[test]
fn b07_invisible_tail_is_stripped_from_message_text() {
    let ev = chat_event("!скіп \u{E0000}", None);
    let m = ChatMessage::from_event(&ev);
    assert_eq!(m.text, "!скіп", "невидимий хвіст має прибиратися, інакше аргумент команди стає «\\u{{E0000}}»");
}

/// M-28: `1e308:1e308` розбирається, але сума в секундах стає нескінченністю.
#[test]
fn m28_parse_seek_rejects_infinite_result() {
    match parse_seek("1e308:1e308", 0.0) {
        None => {}
        Some(v) => assert!(v.is_finite(), "позиція перемотки має бути скінченною, отримали {v}"),
    }
}

/// B-06: номер поза чергою (`!скіп 7` при трьох треках) не повинен перетворюватися на пошук слова «7» у назвах.
#[tokio::test]
async fn b06_number_outside_queue_is_not_a_text_search() {
    let (jb, _dir) = jukebox();
    jb.add(track("aaaaaaaaaaa", "Перша", "Хтось", 200), "u", "u", false);
    jb.add(track("bbbbbbbbbbb", "Друга", "Хтось", 200), "u", "u", false);
    jb.add(track("ccccccccccc", "Maroon 7", "Хтось", 200), "u", "u", false);
    let found = jb.find("7");
    assert!(found.is_none(), "«7» при черзі з 3 треків — це номер поза межами, а не слово: знайдено {:?}", found.map(|(p, t)| (p, t.title)));
}

/// B-18: трек із невідомою тривалістю (0) обходить `max_duration`.
#[tokio::test]
async fn b18_zero_duration_does_not_bypass_max_duration() {
    let (jb, _dir) = jukebox();
    let live = track("lllllllllll", "Лайв-стрім 24/7", "Канал", 0);
    assert!(jb.check(&live, false, None).is_some(), "трек без відомої тривалості не має проходити перевірку max_duration = 420");
}

/// M-21: `max_queue = 0` блокує всі замовлення, хоча для інших лімітів 0 означає «без обмежень».
#[tokio::test]
async fn m21_max_queue_zero_means_unlimited() {
    let mut cfg = Config::default();
    cfg.set("google", "fallback_playlist", json!(""));
    cfg.set("rules", "max_queue", json!(0));
    let (jb, _dir) = jukebox_with(cfg);
    assert_eq!(jb.check_user("viewer", false, None), None, "при max_queue = 0 порожня черга не може бути «переповненою»");
}
