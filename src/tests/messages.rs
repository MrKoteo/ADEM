//! Тесты очереди actionbar и её таймера.

use crate::ui::messages::actionbar::{
    ACTIONBAR_FADE_SECS, ACTIONBAR_MAX_QUEUE, ACTIONBAR_SHOW_SECS, ActionbarUi,
};

#[test]
fn actionbar_queue_keeps_last_five_and_shows_sequentially() {
    let mut ui = ActionbarUi::default();
    for index in 0..(ACTIONBAR_MAX_QUEUE + 2) {
        ui.push(format!("m{index}"));
    }
    let dropped = 2;
    ui.tick(0.0);
    assert_eq!(
        ui.visible().map(|(text, alpha)| (text.to_string(), alpha)),
        Some((format!("m{dropped}"), 1.0))
    );
    ui.tick(ACTIONBAR_SHOW_SECS + ACTIONBAR_FADE_SECS + 0.1);
    assert_eq!(
        ui.visible().map(|(text, alpha)| (text.to_string(), alpha)),
        Some((format!("m{}", dropped + 1), 1.0))
    );
}

#[test]
fn actionbar_fades_out_after_show_time() {
    let mut ui = ActionbarUi::default();
    ui.push("hello".to_string());
    ui.tick(0.0);
    assert_eq!(ui.visible(), Some(("hello", 1.0)));
    ui.tick(ACTIONBAR_SHOW_SECS + ACTIONBAR_FADE_SECS * 0.5);
    assert_eq!(ui.visible(), Some(("hello", 0.5)));
    ui.tick(ACTIONBAR_FADE_SECS);
    assert_eq!(ui.visible(), None);
}

#[test]
fn actionbar_clear_drops_queue() {
    let mut ui = ActionbarUi::default();
    ui.push("one".to_string());
    ui.push("two".to_string());
    ui.tick(0.0);
    ui.clear();
    assert_eq!(ui.visible(), None);
    ui.tick(10.0);
    assert_eq!(ui.visible(), None);
}
