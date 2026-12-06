use super::*;

#[test]
fn wheel_up_selects_previous_slot_and_wraps() {
    assert_eq!(wheel_slot_steps(1.0), -1);
    assert_eq!(cycle_slot(0, wheel_slot_steps(1.0)), MISC_SLOTS - 1);
    assert_eq!(cycle_slot(3, wheel_slot_steps(1.0)), 2);
}

#[test]
fn wheel_down_selects_next_slot_and_wraps() {
    assert_eq!(wheel_slot_steps(-1.0), 1);
    assert_eq!(cycle_slot(MISC_SLOTS - 1, wheel_slot_steps(-1.0)), 0);
    assert_eq!(cycle_slot(3, wheel_slot_steps(-1.0)), 4);
}

#[test]
fn fast_wheel_moves_several_slots_but_never_more_than_a_full_cycle() {
    assert_eq!(wheel_slot_steps(3.0), -3);
    assert_eq!(cycle_slot(0, wheel_slot_steps(3.0)), MISC_SLOTS - 3);
    assert_eq!(wheel_slot_steps(99.0), -(MISC_SLOTS as i32));
    assert_eq!(cycle_slot(2, wheel_slot_steps(99.0)), 2);
}

#[test]
fn sub_notch_trackpad_delta_does_not_switch() {
    assert_eq!(wheel_slot_steps(0.0), 0);
    assert_eq!(wheel_slot_steps(0.2), 0);
    assert_eq!(wheel_slot_steps(-0.4), 0);
}

#[test]
fn trackpad_fractions_accumulate_until_a_notch() {
    let mut pending = 0.0;
    for _ in 0..4 {
        assert_eq!(take_wheel_steps(&mut pending, 0.1), 0);
    }
    assert_eq!(take_wheel_steps(&mut pending, 0.1), -1);
    assert_eq!(pending, 0.0);
}

#[test]
fn opposite_scroll_directions_cancel_out() {
    let mut pending = 0.0;
    assert_eq!(take_wheel_steps(&mut pending, 0.4), 0);
    assert_eq!(take_wheel_steps(&mut pending, -0.3), 0);
    assert_eq!(take_wheel_steps(&mut pending, -0.6), 1);
    assert_eq!(pending, 0.0);
}
