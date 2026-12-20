// SPDX-License-Identifier: MPL-2.0
//! Semantic pad actions (ADR-0024 §5): they reach the pass in order with
//! their device and glyph set, never become egui keys, and leave the
//! desktop's `PadKey` adapter as it was.
use top_ui::{
    Key, Modifiers, PadAction, PadActionEvent, PadControl, PadDeviceId, PadGlyphSet, UiBridge,
    UiEvent, UiInput,
};

const INPUT: UiInput = UiInput {
    size: [640, 360],
    scale: 1.,
    time: 0.,
    focused: true,
};

#[derive(Default)]
struct Seen {
    actions: Vec<PadActionEvent>,
    glyphs: PadGlyphSet,
    enter: bool,
    escape: bool,
}

fn pass(bridge: &mut UiBridge, time: f64, events: Vec<UiEvent>) -> Seen {
    let mut seen = Seen::default();
    bridge
        .run(UiInput { time, ..INPUT }, events, |ui| {
            seen.actions = top_ui::pad_actions(ui.ctx());
            seen.glyphs = top_ui::pad_glyphs(ui.ctx());
            seen.enter = ui.input(|i| i.key_pressed(Key::Enter));
            seen.escape = ui.input(|i| i.key_pressed(Key::Escape));
        })
        .textures
        .clear();
    seen
}

fn action(device: u32, glyphs: PadGlyphSet, action: PadAction, repeat: bool) -> UiEvent {
    UiEvent::PadAction(PadActionEvent {
        device: PadDeviceId(device),
        glyphs,
        action,
        repeat,
        pressed: true,
    })
}

#[test]
fn pad_actions_reach_one_pass_in_order_and_are_not_keys() {
    let mut bridge = UiBridge::default();
    let seen = pass(
        &mut bridge,
        0.,
        vec![
            action(7, PadGlyphSet::PlayStation, PadAction::Down, false),
            action(7, PadGlyphSet::PlayStation, PadAction::Down, true),
            action(7, PadGlyphSet::PlayStation, PadAction::Confirm, false),
            action(7, PadGlyphSet::PlayStation, PadAction::Back, false),
        ],
    );
    let kinds: Vec<_> = seen.actions.iter().map(|a| (a.action, a.repeat)).collect();
    assert_eq!(
        kinds,
        [
            (PadAction::Down, false),
            (PadAction::Down, true),
            (PadAction::Confirm, false),
            (PadAction::Back, false)
        ]
    );
    assert!(seen.actions.iter().all(|a| a.device == PadDeviceId(7)));
    assert_eq!(seen.glyphs, PadGlyphSet::PlayStation);
    // Confirm and Back are semantic: no Enter or Escape reaches egui.
    assert!(!seen.enter && !seen.escape);

    // The next pass starts empty but keeps the owner's glyphs.
    let next = pass(&mut bridge, 0.1, Vec::new());
    assert!(next.actions.is_empty());
    assert_eq!(next.glyphs, PadGlyphSet::PlayStation);
}

#[test]
fn pad_key_still_types_keys_for_the_desktop() {
    let mut bridge = UiBridge::default();
    let seen = pass(
        &mut bridge,
        0.,
        vec![UiEvent::PadKey {
            key: Key::Enter,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(seen.enter);
    assert!(seen.actions.is_empty());
    assert_eq!(seen.glyphs, PadGlyphSet::Generic);
}

#[test]
fn scroll_and_quick_menu_carry_their_payload() {
    let mut bridge = UiBridge::default();
    let seen = pass(
        &mut bridge,
        0.,
        vec![
            action(3, PadGlyphSet::Switch, PadAction::Scroll(0.25, -0.5), false),
            action(3, PadGlyphSet::Switch, PadAction::QuickMenu, false),
        ],
    );
    assert_eq!(seen.actions[0].action, PadAction::Scroll(0.25, -0.5));
    assert_eq!(seen.actions[1].action, PadAction::QuickMenu);
    assert_eq!(seen.glyphs, PadGlyphSet::Switch);
}

#[test]
fn hint_labels_use_glyphs_and_accessible_names_use_positions() {
    assert_eq!(PadGlyphSet::Switch.label(PadAction::Confirm.control()), "B");
    assert_eq!(
        PadGlyphSet::Switch.accessible_name(PadAction::Confirm.control()),
        "South button"
    );
    assert_eq!(
        PadGlyphSet::Generic.label(PadControl::LeftShoulder),
        "Left shoulder"
    );
    assert_eq!(PadGlyphSet::PlayStation.label(PadControl::East), "○");
}
