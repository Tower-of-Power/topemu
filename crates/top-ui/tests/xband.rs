// SPDX-License-Identifier: MPL-2.0
use top_ui::{
    Key, Modifiers, UiBridge, UiEvent, UiFrame, UiInput,
    accesskit::{Action, ActionRequest, Role, TreeId},
    xband::{Answer, Candidate, Console, Picker},
};

fn pass(
    bridge: &mut UiBridge,
    picker: &mut Picker,
    games: &[Candidate],
    key: Option<Key>,
    pad: bool,
) -> Option<Answer> {
    draw(bridge, picker, games, None, key_events(key, pad)).0
}

fn key_events(key: Option<Key>, pad: bool) -> impl Iterator<Item = UiEvent> {
    key.into_iter().flat_map(move |key| {
        [true, false].map(move |pressed| {
            if pad {
                UiEvent::PadKey {
                    key,
                    pressed,
                    modifiers: Modifiers::NONE,
                }
            } else {
                UiEvent::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }
            }
        })
    })
}

fn draw(
    bridge: &mut UiBridge,
    picker: &mut Picker,
    games: &[Candidate],
    installed: Option<usize>,
    events: impl IntoIterator<Item = UiEvent>,
) -> (Option<Answer>, UiFrame) {
    let mut answer = None;
    let mut frame = bridge.run(
        UiInput {
            size: [900, 640],
            scale: 1.,
            time: 0.,
            focused: true,
        },
        events,
        |ui| {
            answer = picker.show(ui, games, installed);
        },
    );
    frame.textures.clear();
    (answer, frame)
}

#[test]
fn enter_from_named_search_starts_first_match_after_a_rescan() {
    let games = [
        Candidate {
            title: "Not related".into(),
            compatible: false,
            incompatible_board: None,
        },
        Candidate {
            title: "Match A".into(),
            compatible: false,
            incompatible_board: None,
        },
        Candidate {
            title: "Match B".into(),
            compatible: false,
            incompatible_board: None,
        },
    ];
    let mut picker = Picker::default();
    picker.select(2);
    let mut bridge = UiBridge::default();
    draw(&mut bridge, &mut picker, &games, None, []);
    let (_, frame) = draw(&mut bridge, &mut picker, &games, None, []);
    let focus = search_focus(frame);
    draw(&mut bridge, &mut picker, &games, None, [focus]);
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::Enter), false),
        None
    );
    assert_eq!(picker.selected(), Some(2));
    let (_, frame) = draw(&mut bridge, &mut picker, &games, None, []);
    draw(
        &mut bridge,
        &mut picker,
        &games,
        None,
        [search_focus(frame)],
    );
    draw(
        &mut bridge,
        &mut picker,
        &games,
        None,
        [UiEvent::Text("Match".into())],
    );
    picker.replace_rows(Some(2));
    draw(&mut bridge, &mut picker, &games, None, []);
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::Enter), false),
        Some(Answer::Start(1))
    );
}

fn search_focus(frame: UiFrame) -> UiEvent {
    let tree = frame.accessibility.unwrap();
    let (id, _) = tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.role() == Role::TextInput
                && tree.nodes.iter().any(|(label_id, label)| {
                    node.labelled_by().contains(label_id)
                        && label.value() == Some("Search other games")
                })
        })
        .expect("search field must have an accessible label");
    UiEvent::Accessibility(ActionRequest {
        action: Action::Focus,
        target_node: *id,
        target_tree: TreeId::ROOT,
        data: None,
    })
}

#[test]
fn restart_explains_the_inserted_game_and_search_starts_a_different_match() {
    let games = ["Match A", "Match B"].map(|title| Candidate {
        title: title.into(),
        compatible: false,
        incompatible_board: None,
    });
    let mut picker = Picker::default();
    let mut bridge = UiBridge::default();
    draw(&mut bridge, &mut picker, &games, Some(0), []);
    let (_, frame) = draw(&mut bridge, &mut picker, &games, Some(0), []);
    let tree = frame.accessibility.as_ref().unwrap();
    assert!(tree.nodes.iter().any(|(_, node)| {
        node.role() == Role::Button
            && node.label() == Some("Match A Inserted")
            && node.description() == Some("Currently inserted")
    }));
    assert!(tree.nodes.iter().any(|(_, node)| {
        node.label() == Some("Restart now")
            && node.is_disabled()
            && node.description() == Some("Choose a different game to restart XBAND.")
    }));
    draw(
        &mut bridge,
        &mut picker,
        &games,
        Some(0),
        [search_focus(frame)],
    );
    draw(
        &mut bridge,
        &mut picker,
        &games,
        Some(0),
        [UiEvent::Text("Match".into())],
    );
    assert_eq!(
        draw(
            &mut bridge,
            &mut picker,
            &games,
            Some(0),
            key_events(Some(Key::Enter), false)
        )
        .0,
        Some(Answer::Start(1))
    );
}

#[test]
fn xband_picker_preselects_compatible_and_accepts_arrows_enter_and_escape() {
    let games = [
        Candidate {
            title: "An ordinary game".into(),
            compatible: false,
            incompatible_board: None,
        },
        Candidate {
            title: "First compatible game".into(),
            compatible: true,
            incompatible_board: None,
        },
        Candidate {
            title: "Second compatible game".into(),
            compatible: true,
            incompatible_board: None,
        },
    ];
    let mut picker = Picker::default();
    let mut bridge = UiBridge::default();
    for _ in 0..3 {
        assert_eq!(pass(&mut bridge, &mut picker, &games, None, false), None);
    }
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::Enter), false),
        Some(Answer::Start(1))
    );
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::ArrowDown), true),
        None
    );
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::Enter), true),
        Some(Answer::Start(2))
    );
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::Escape), true),
        Some(Answer::Cancel)
    );
}

#[test]
fn xband_picker_gives_a_remembered_other_game_keyboard_focus() {
    let games = [
        Candidate {
            title: "Compatible game".into(),
            compatible: true,
            incompatible_board: None,
        },
        Candidate {
            title: "Remembered game".into(),
            compatible: false,
            incompatible_board: None,
        },
    ];
    let mut picker = Picker::default();
    picker.select(1);
    let mut bridge = UiBridge::default();
    for _ in 0..3 {
        pass(&mut bridge, &mut picker, &games, None, false);
    }
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::Enter), false),
        Some(Answer::Start(1))
    );
}

#[test]
fn snes_xband_picker_flags_incompatible_coprocessor_boards_and_blocks_start() {
    let games = [
        Candidate {
            title: "SA-1 Game".into(),
            compatible: false,
            incompatible_board: Some("SA-1".into()),
        },
        Candidate {
            title: "Compatible SNES Game".into(),
            compatible: true,
            incompatible_board: None,
        },
        Candidate {
            title: "Other SNES Game".into(),
            compatible: false,
            incompatible_board: None,
        },
    ];
    let mut picker = Picker::for_console(Console::Snes);
    let mut bridge = UiBridge::default();
    for _ in 0..3 {
        assert_eq!(pass(&mut bridge, &mut picker, &games, None, false), None);
    }
    // Compatible game is preselected over both other and incompatible games.
    assert_eq!(picker.selected(), Some(1));
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::Enter), false),
        Some(Answer::Start(1))
    );

    // Selecting an incompatible coprocessor board disables Start and flags the board.
    picker.select(0);
    draw(&mut bridge, &mut picker, &games, None, []);
    let (_, frame) = draw(&mut bridge, &mut picker, &games, None, []);
    let tree = frame.accessibility.as_ref().unwrap();
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.value() == Some("Other Super Nintendo games"))
    );
    assert!(tree.nodes.iter().any(|(_, node)| {
        node.role() == Role::Button
            && node.label() == Some("SA-1 Game Unsupported (SA-1)")
            && node.description() == Some("SA-1 cartridge boards cannot be used with XBAND.")
    }));
    assert!(tree.nodes.iter().any(|(_, node)| {
        node.label() == Some("Start")
            && node.is_disabled()
            && node.description() == Some("SA-1 cartridge boards cannot be used with XBAND.")
    }));
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::Enter), false),
        None
    );

    // Searching for the incompatible board and pressing Enter never starts it.
    let focus = search_focus(frame);
    draw(&mut bridge, &mut picker, &games, None, [focus]);
    draw(
        &mut bridge,
        &mut picker,
        &games,
        None,
        [UiEvent::Text("SA-1".into())],
    );
    assert_eq!(
        pass(&mut bridge, &mut picker, &games, Some(Key::Enter), false),
        None
    );
}
