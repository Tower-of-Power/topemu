// SPDX-License-Identifier: MPL-2.0
//! UX-D5 (#1054, ADR-0024 §4 and §10): the living room's Home menu, its
//! navigation cues, the selection handed between presentations, the
//! 10-foot rules at 720p, 1080p and 4K across the player's interface
//! scales, and fast movement through a large library with Japanese,
//! Chinese and Korean titles.
//!
//! Every pass receives only `UiEvent::PadAction`s; the tests read what the
//! living room asks of the host, where its focus is, what the
//! accessibility tree reports and what each pass drew.
use egui::{Rect, accesskit::TreeUpdate, pos2};
use top_ui::{
    PadAction, PadActionEvent, PadDeviceId, PadGlyphSet, UiBridge, UiEvent, UiInput,
    game_list::{CartridgeDetails, Game, GameId, System},
    layout_scale::{MIN_BODY, MIN_TARGET, UiScale},
    living_room::{
        ItemKey, LivingRoomHook, LivingRoomModel, LivingRoomOutput, MenuItem, NavSound, Screen,
        ShelfKey, Target,
    },
    shell::{Shell, ShellCommand},
};

const ADDED: i64 = 1_734_000_000;
/// The reference layout's height (ADR-0024 §4).
const REFERENCE_HEIGHT: f32 = 1080.;

fn game(id: u64, title: &str, system: System, added: i64) -> Game {
    Game {
        id: GameId(id),
        title: title.into(),
        details: CartridgeDetails::default(),
        sha1: None,
        system: None,
        catalogue_system: system,
        region: None,
        size_bytes: None,
        date_added: Some(added),
        favourite: false,
        last_played: None,
    }
}

/// Two Mega Drive games and one Master System game.
fn library() -> Vec<Game> {
    vec![
        game(1, "Alpha", System::MegaDrive, ADDED),
        game(2, "Beta", System::MegaDrive, ADDED + 20),
        game(3, "Gamma", System::MasterSystem, ADDED + 10),
    ]
}

struct Room {
    bridge: UiBridge,
    shell: Shell,
    tick: u32,
    size: [u32; 2],
    scale: UiScale,
    running: Option<GameId>,
}

impl Room {
    fn new(games: Vec<Game>) -> Self {
        let mut shell = Shell::default();
        shell.library.set_games(games);
        Self {
            bridge: UiBridge::default(),
            shell,
            tick: 0,
            size: [1920, 1080],
            scale: UiScale::DEFAULT,
            running: None,
        }
    }

    /// One pass with these pad presses.
    fn pass(&mut self, actions: &[PadAction]) -> (LivingRoomOutput, TreeUpdate) {
        self.tick += 1;
        let events: Vec<UiEvent> = actions
            .iter()
            .map(|&action| {
                UiEvent::PadAction(PadActionEvent {
                    device: PadDeviceId(0),
                    glyphs: PadGlyphSet::Xbox,
                    action,
                    repeat: false,
                    pressed: true,
                })
            })
            .collect();
        let model = LivingRoomModel {
            scale: self.scale,
            running: self.running,
            ..LivingRoomModel::default()
        };
        let shell = &mut self.shell;
        let mut output = None;
        let mut frame = self.bridge.run(
            UiInput {
                size: self.size,
                scale: 1.,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            events,
            |ui| output = Some(shell.show_living_room(ui, &model)),
        );
        frame.textures.clear();
        (
            output.expect("the living room drew"),
            frame.accessibility.expect("an accessibility tree"),
        )
    }

    /// Presses each action in its own pass and returns the last output.
    fn press(&mut self, actions: &[PadAction]) -> LivingRoomOutput {
        let mut last = LivingRoomOutput::default();
        for action in actions {
            last = self.pass(&[*action]).0;
        }
        last
    }

    fn target(&self) -> Option<Target> {
        self.shell.living_room.focus().target()
    }

    fn screen(&self) -> Screen {
        self.shell.living_room.focus().screen()
    }

    /// Checks the last pass against the 10-foot rules at the reference
    /// layout: text of at least 24 and targets of at least 64 reference
    /// pixels, everything inside the safe area, one focused target, and
    /// the tree's focus on that target's node with its bounds.
    fn check(&self, tree: &TreeUpdate, scene: &str) {
        let report = self.shell.living_room.report();
        // Points (one per pixel here) to reference pixels of the 1080p
        // layout.
        #[allow(clippy::cast_precision_loss)] // A window height.
        let reference = REFERENCE_HEIGHT / self.size[1] as f32;
        let safe = report.safe.expand(0.5);
        assert!(!report.texts.is_empty(), "{scene}: nothing was written");
        for run in &report.texts {
            assert!(
                run.size * report.unit * reference >= MIN_BODY - 0.01,
                "{scene}: {:?} is {} reference pixels",
                run.words,
                run.size * report.unit * reference
            );
            assert!(
                safe.contains_rect(run.rect),
                "{scene}: {:?} leaves the safe area at {:?} (safe {:?})",
                run.words,
                run.rect,
                report.safe
            );
        }
        for target in &report.targets {
            let side = target.rect.width().min(target.rect.height()) * reference;
            assert!(
                side >= MIN_TARGET - 0.5,
                "{scene}: {:?} is {side} reference pixels across",
                target.label
            );
            assert!(
                safe.contains_rect(target.rect),
                "{scene}: {:?} leaves the safe area at {:?}",
                target.label,
                target.rect
            );
        }
        let focused: Vec<_> = report.targets.iter().filter(|run| run.focused).collect();
        assert_eq!(focused.len(), 1, "{scene}: one focused target");
        let node = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .map_or_else(
                || panic!("{scene}: the tree's focus is not in the tree"),
                |(_, node)| node,
            );
        assert_eq!(
            node.label(),
            Some(focused[0].label.as_str()),
            "{scene}: the tree's focus and the ring disagree"
        );
        let bounds = node
            .bounds()
            .unwrap_or_else(|| panic!("{scene}: the focused node has no bounds"));
        #[allow(clippy::cast_possible_truncation)] // Points on a screen.
        let seen = Rect::from_min_max(
            pos2(bounds.x0 as f32, bounds.y0 as f32),
            pos2(bounds.x1 as f32, bounds.y1 as f32),
        );
        let rect = focused[0].rect;
        assert!(
            (seen.min - rect.min).length() < 1. && (seen.max - rect.max).length() < 1.,
            "{scene}: the focused node is at {seen:?} in the tree and {rect:?} on screen"
        );
    }
}

#[allow(clippy::unnecessary_wraps)] // Matches `Room::target() -> Option<Target>`.
fn menu_at(index: usize) -> Option<Target> {
    Some(Target {
        shelf: ShelfKey::Choices,
        item: ItemKey::Choice(index),
    })
}

#[allow(clippy::unnecessary_wraps)] // Matches `Room::target() -> Option<Target>`.
fn game_at(shelf: ShelfKey, id: u64) -> Option<Target> {
    Some(Target {
        shelf,
        item: ItemKey::Game(GameId(id)),
    })
}

#[test]
fn start_opens_the_home_menu_and_back_returns_to_the_tile() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.press(&[PadAction::Down, PadAction::Right]);
    let tile = game_at(ShelfKey::System(System::MegaDrive), 2);
    assert_eq!(room.target(), tile);

    let out = room.press(&[PadAction::Menu]);
    assert_eq!(room.screen(), Screen::Menu);
    assert_eq!(out.hooks, [LivingRoomHook::Menu]);
    assert!(out.commands.is_empty());
    assert_eq!(out.sounds, [NavSound::Select]);
    assert_eq!(room.target(), menu_at(0), "Switch to desktop first");

    let out = room.press(&[PadAction::Back]);
    assert_eq!(room.screen(), Screen::Home);
    assert_eq!(out.sounds, [NavSound::Back]);
    assert_eq!(room.target(), tile);

    // Start again closes it too.
    room.press(&[PadAction::Menu]);
    let out = room.press(&[PadAction::Menu]);
    assert_eq!(room.screen(), Screen::Home);
    assert_eq!(out.sounds, [NavSound::Back]);
    assert_eq!(room.target(), tile);
}

#[test]
fn switch_to_desktop_and_quit_leave_as_shell_commands() {
    assert_eq!(
        MenuItem::all(false),
        [
            MenuItem::SwitchToDesktop,
            MenuItem::Settings,
            MenuItem::Quit
        ]
    );
    let mut room = Room::new(library());
    room.pass(&[]);
    room.press(&[PadAction::Menu]);
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::SwitchToDesktop]);
    assert_eq!(room.screen(), Screen::Home, "the menu closed");

    room.press(&[PadAction::Menu]);
    for _ in 0..2 {
        let out = room.press(&[PadAction::Down]);
        assert_eq!(out.sounds, [NavSound::Move]);
    }
    let out = room.press(&[PadAction::Down]);
    assert_eq!(out.sounds, [NavSound::Error], "the last answer is an end");
    assert_eq!(room.target(), menu_at(2));
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::Quit]);
    assert_eq!(out.sounds, [NavSound::Select]);
}

#[test]
fn return_to_game_comes_first_while_a_game_runs() {
    assert_eq!(
        MenuItem::all(true),
        [
            MenuItem::ReturnToGame,
            MenuItem::SwitchToDesktop,
            MenuItem::Settings,
            MenuItem::Quit
        ]
    );
    let mut room = Room::new(library());
    room.running = Some(GameId(1));
    room.pass(&[]);
    room.press(&[PadAction::Menu]);
    assert_eq!(room.target(), menu_at(0));
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::ReturnToGame]);
}

#[test]
fn the_home_menu_opens_over_a_game_page_and_back_returns_to_it() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.press(&[PadAction::Confirm]);
    assert_eq!(room.screen(), Screen::Game(GameId(3)));
    room.press(&[PadAction::Menu]);
    assert_eq!(room.screen(), Screen::Menu);
    assert_eq!(
        room.shell.living_room.selected_game(),
        Some(GameId(3)),
        "the page's game stays the selection under the menu"
    );
    room.press(&[PadAction::Back]);
    assert_eq!(room.screen(), Screen::Game(GameId(3)));
}

#[test]
fn moves_selections_backs_and_ends_name_their_cues() {
    let mut room = Room::new(library());
    room.pass(&[]);
    // The Master System shelf holds one game: Right is an end.
    assert_eq!(room.press(&[PadAction::Right]).sounds, [NavSound::Error]);
    assert_eq!(room.press(&[PadAction::Down]).sounds, [NavSound::Move]);
    assert_eq!(room.press(&[PadAction::Right]).sounds, [NavSound::Move]);
    // Back on Home closes nothing.
    assert_eq!(room.press(&[PadAction::Back]).sounds, [NavSound::Error]);
    assert_eq!(room.press(&[PadAction::Confirm]).sounds, [NavSound::Select]);
    assert_eq!(room.press(&[PadAction::Back]).sounds, [NavSound::Back]);
    // A pass with two presses names both, in order.
    let (out, _) = room.pass(&[PadAction::Left, PadAction::Left]);
    assert_eq!(out.sounds, [NavSound::Move, NavSound::Error]);
}

#[test]
fn the_selection_crosses_between_the_desktop_and_the_living_room() {
    let mut room = Room::new(library());
    room.pass(&[]);
    // The desktop list selects Beta; entering focuses its tile on its
    // console's shelf.
    room.shell.library.select(GameId(2));
    let selected = room.shell.library.selection();
    assert_eq!(selected, Some(GameId(2)));
    room.shell.living_room.go_home();
    room.shell.living_room.focus_game(GameId(2));
    assert_eq!(room.shell.living_room.selected_game(), Some(GameId(2)));
    room.pass(&[]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MegaDrive), 2)
    );
    // The player moves to Alpha; leaving selects it in the desktop list.
    room.press(&[PadAction::Left]);
    let chosen = room.shell.living_room.selected_game();
    assert_eq!(chosen, Some(GameId(1)));
    room.shell.library.select(GameId(1));
    assert_eq!(room.shell.library.selection(), Some(GameId(1)));
    // A game that left the library is never selected.
    room.shell.library.select(GameId(99));
    assert_eq!(room.shell.library.selection(), Some(GameId(1)));
}

#[test]
fn home_and_its_menu_meet_the_ten_foot_rules_at_720p_1080p_and_4k() {
    for size in [[1280, 720], [1920, 1080], [3840, 2160]] {
        for scale in [0.75, 1., 1.5] {
            let mut room = Room::new(library());
            room.size = size;
            room.scale = UiScale::new(scale);
            let scene = format!("{}x{} at {scale}", size[0], size[1]);
            let (_, tree) = room.pass(&[]);
            room.check(&tree, &format!("home, {scene}"));
            let (_, tree) = room.pass(&[PadAction::Down, PadAction::Right]);
            room.check(&tree, &format!("home, moved, {scene}"));
            let (_, tree) = room.pass(&[PadAction::Menu]);
            assert_eq!(room.screen(), Screen::Menu);
            room.check(&tree, &format!("menu, {scene}"));
            let (_, tree) = room.pass(&[PadAction::Down]);
            room.check(&tree, &format!("menu, moved, {scene}"));
            room.running = Some(GameId(1));
            let (_, tree) = room.pass(&[]);
            room.check(&tree, &format!("menu with a game, {scene}"));
        }
    }
}

/// A library of a thousand games, most with Japanese, Chinese or Korean
/// titles and none with downloaded art.
fn large_library() -> Vec<Game> {
    let systems = [
        System::MegaDrive,
        System::MasterSystem,
        System::GameGear,
        System::MegaCd,
    ];
    (0..1000_u64)
        .map(|id| {
            let title = match id % 4 {
                0 => format!("ソニック・ザ・ヘッジホッグ {id}"),
                1 => format!("三國志 第{id}章"),
                2 => format!("슈퍼 모험 {id}"),
                _ => format!("Puzzle Quest {id}"),
            };
            let system = systems[usize::try_from(id % 4).unwrap()];
            let added = ADDED + i64::try_from(id).unwrap();
            let mut entry = game(id, &title, system, added);
            entry.favourite = id % 7 == 0;
            entry
        })
        .collect()
}

#[test]
fn fast_movement_through_a_large_cjk_library_stays_virtualised() {
    let mut room = Room::new(large_library());
    let (_, tree) = room.pass(&[]);
    room.check(&tree, "large library, first pass");
    assert_eq!(room.shell.living_room.home_builds(), 1);
    let cards = room.shell.living_room.report().targets.len();
    assert!(
        (1..=6).contains(&cards),
        "{cards} cards drawn for a shelf of 250"
    );
    let bursts: [&[PadAction]; 6] = [
        &[PadAction::Right, PadAction::Right, PadAction::Right],
        &[PadAction::PageNext, PadAction::Right],
        &[PadAction::Down, PadAction::Right],
        &[PadAction::NextTab, PadAction::PageNext],
        &[PadAction::Up, PadAction::PageNext, PadAction::PageNext],
        &[PadAction::PrevTab, PadAction::Right],
    ];
    let mut scrolled = 0;
    for step in 0..240 {
        let (_, tree) = room.pass(bursts[step % bursts.len()]);
        if let Some(target) = room.target() {
            scrolled = scrolled.max(room.shell.living_room.focus().start(target.shelf));
        }
        let report = room.shell.living_room.report();
        assert!(
            report.targets.len() <= cards,
            "pass {step}: {} cards drawn",
            report.targets.len()
        );
        assert_eq!(
            report
                .targets
                .iter()
                .filter(|target| target.focused)
                .count(),
            1,
            "pass {step}"
        );
        // The picture plan names the cards on screen, a neighbour each
        // side, the hero's cover and its backdrop: never the shelf.
        let requests = room.shell.library.media_plan().requests.len();
        assert!(requests <= cards + 4, "pass {step}: {requests} pictures");
        if step % 40 == 0 {
            room.check(&tree, &format!("large library, pass {step}"));
        }
    }
    assert_eq!(
        room.shell.living_room.home_builds(),
        1,
        "moving never rebuilds Home's shelves"
    );
    let target = room.target().expect("a focused tile");
    let ItemKey::Game(id) = target.item else {
        panic!("Home focuses games, not {target:?}");
    };
    assert!(scrolled > 0, "the shelves scrolled under the bursts");
    assert_eq!(room.shell.living_room.selected_game(), Some(id));

    // A catalogue change rebuilds them once and keeps a valid focus.
    let mut fewer = large_library();
    fewer.retain(|game| game.id != id);
    room.shell.library.set_games(fewer);
    let (_, tree) = room.pass(&[]);
    assert_eq!(room.shell.living_room.home_builds(), 2);
    room.check(&tree, "large library, the focused game removed");
    assert_ne!(room.shell.living_room.selected_game(), Some(id));
    room.pass(&[PadAction::Right]);
    assert_eq!(room.shell.living_room.home_builds(), 2);
}
