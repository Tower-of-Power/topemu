// SPDX-License-Identifier: MPL-2.0
//! The living room driven by a pad alone (UX-D2, ADR-0024): every pass
//! below receives only `UiEvent::PadAction`s, and the tests read what the
//! living room asks of the host, where its focus is, what the accessibility
//! tree reports and what the 10-foot measures are.
use std::path::{Path, PathBuf};

use egui::accesskit::TreeUpdate;
use top_ui::{
    PadAction, PadActionEvent, PadDeviceId, PadGlyphSet, UiBridge, UiEvent, UiInput,
    game_list::{CartridgeDetails, Game, GameId, LastPlayed, System},
    layout_scale::{MIN_BODY, MIN_TARGET, UiScale},
    living_room::{
        FirstRunStep, FolderEntry, FolderPurpose, FolderSource, ItemKey, LivingRoomHook,
        LivingRoomModel, LivingRoomOutput, PageAction, Recovery, Screen, ShelfKey, Target,
    },
    save_thumbnails::{LatestSave, RecentSave},
    shell::{Shell, ShellCommand, SlotNumber},
};

const ADDED: i64 = 1_734_000_000;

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

/// Two Mega Drive games and one Master System game. The Master System shelf
/// comes first in the canonical order.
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
    scale: UiScale,
}

impl Room {
    fn new(games: Vec<Game>) -> Self {
        let mut shell = Shell::default();
        shell.library.set_games(games);
        Self {
            bridge: UiBridge::default(),
            shell,
            tick: 0,
            scale: UiScale::DEFAULT,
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
            ..LivingRoomModel::default()
        };
        let shell = &mut self.shell;
        let mut output = None;
        let frame = self.bridge.run(
            UiInput {
                size: [1920, 1080],
                scale: 1.,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            events,
            |ui| output = Some(shell.show_living_room(ui, &model)),
        );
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
}

fn at(shelf: ShelfKey, item: ItemKey) -> Option<Target> {
    Some(Target { shelf, item })
}

fn game_at(shelf: ShelfKey, id: u64) -> Option<Target> {
    at(shelf, ItemKey::Game(GameId(id)))
}

#[test]
fn a_pad_alone_goes_from_home_to_a_running_game() {
    let mut room = Room::new(library());
    room.pass(&[]);
    assert_eq!(room.screen(), Screen::Home);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MasterSystem), 3)
    );

    room.press(&[PadAction::Down, PadAction::Right]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MegaDrive), 2)
    );

    let out = room.press(&[PadAction::Confirm]);
    assert!(out.commands.is_empty(), "Confirm on Home opens the page");
    assert_eq!(room.screen(), Screen::Game(GameId(2)));
    assert_eq!(
        room.target(),
        at(ShelfKey::Actions, ItemKey::Action(PageAction::Play)),
        "with no save state, Play takes the focus"
    );

    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::Launch(GameId(2))]);
    assert!(out.hooks.is_empty());
}

#[test]
fn back_returns_to_the_tile_that_opened_the_page() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.press(&[PadAction::Down, PadAction::Right, PadAction::Details]);
    assert_eq!(
        room.screen(),
        Screen::Game(GameId(2)),
        "Details opens it too"
    );
    room.press(&[PadAction::Right, PadAction::Right]);
    room.press(&[PadAction::Back]);
    assert_eq!(room.screen(), Screen::Home);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MegaDrive), 2)
    );
}

#[test]
fn shoulders_jump_between_console_shelves_and_shelves_follow_the_catalogue() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.press(&[PadAction::NextTab]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MegaDrive), 1)
    );
    room.press(&[PadAction::NextTab]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MegaDrive), 1),
        "Recently added is not a console shelf"
    );
    room.press(&[PadAction::Down]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::RecentlyAdded, 2),
        "Recently added lists the newest first"
    );
    room.press(&[PadAction::PrevTab]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MegaDrive), 1),
        "the jump keeps the column"
    );
}

#[test]
fn favourites_toggle_through_a_command_and_get_a_shelf() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.press(&[PadAction::Confirm, PadAction::Right]);
    assert_eq!(
        room.target(),
        at(ShelfKey::Actions, ItemKey::Action(PageAction::Favourite))
    );
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::ToggleFavourite(GameId(3))]);

    // The host saves it and publishes the library again.
    let mut games = library();
    games[2].favourite = true;
    room.shell.library.set_games(games);
    room.press(&[
        PadAction::Back,
        PadAction::Down,
        PadAction::Down,
        PadAction::Down,
    ]);
    assert_eq!(room.target(), game_at(ShelfKey::Favourites, 3));
}

#[test]
fn a_removed_game_hands_the_focus_on() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.press(&[PadAction::Down, PadAction::Right]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MegaDrive), 2)
    );

    room.shell
        .library
        .set_games(library().into_iter().filter(|game| game.id != GameId(2)));
    room.pass(&[]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MegaDrive), 1),
        "the item now at its place, else the last one"
    );

    room.shell
        .library
        .set_games([game(3, "Gamma", System::MasterSystem, ADDED)]);
    room.pass(&[]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::RecentlyAdded, 3),
        "a shelf that is gone gives the focus to the shelf below"
    );
}

#[test]
fn an_open_page_closes_when_its_game_leaves_the_library() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.press(&[PadAction::Confirm]);
    assert_eq!(room.screen(), Screen::Game(GameId(3)));
    room.shell
        .library
        .set_games(library().into_iter().filter(|game| game.id != GameId(3)));
    room.pass(&[]);
    assert_eq!(room.screen(), Screen::Home);
}

#[test]
fn continue_resumes_from_the_latest_save_state() {
    let mut games = library();
    games[0].last_played = Some(LastPlayed {
        unix_seconds: ADDED + 100,
        label: "Today".into(),
    });
    let mut room = Room::new(games);
    let slot = SlotNumber::new(4).expect("slot 4");
    room.shell.library.set_recent_saves([RecentSave {
        game: GameId(1),
        latest: Some(LatestSave {
            slot,
            unix_seconds: Some(ADDED + 100),
            saved: Some("Today 20:00".into()),
            thumbnail: std::sync::Arc::new(egui::ColorImage::filled(
                [8, 6],
                egui::Color32::DARK_BLUE,
            )),
        }),
        unreadable: 0,
    }]);
    room.pass(&[]);
    assert_eq!(room.target(), game_at(ShelfKey::Continue, 1));

    room.press(&[PadAction::Confirm]);
    assert_eq!(
        room.target(),
        at(ShelfKey::Actions, ItemKey::Action(PageAction::Continue)),
        "a game with a save state offers Continue first"
    );
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(
        out.commands,
        [ShellCommand::ResumeFromState {
            game: GameId(1),
            slot: None,
        }]
    );
}

#[test]
fn a_failed_continue_offers_play_from_the_start_or_back() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.shell
        .living_room
        .open_recovery(Recovery::ContinueFailed {
            game: GameId(1),
            message: "Slot 4 could not be read.".into(),
        });
    room.pass(&[]);
    assert_eq!(room.target(), at(ShelfKey::Choices, ItemKey::Choice(0)));
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::Launch(GameId(1))]);
    assert_eq!(out.hooks, [LivingRoomHook::RecoveryClosed]);
    assert_eq!(room.screen(), Screen::Home);

    room.shell
        .living_room
        .open_recovery(Recovery::ContinueFailed {
            game: GameId(1),
            message: "Slot 4 could not be read.".into(),
        });
    room.pass(&[]);
    let out = room.press(&[PadAction::Back]);
    assert!(out.commands.is_empty());
    assert_eq!(out.hooks, [LivingRoomHook::RecoveryClosed]);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MasterSystem), 3)
    );
}

#[test]
fn launch_errors_and_media_choices_answer_by_pad() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.shell.living_room.open_recovery(Recovery::LaunchError {
        game: Some(GameId(2)),
        message: "The file could not be read.".into(),
    });
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::Launch(GameId(2))], "Try again");

    room.shell.living_room.open_recovery(Recovery::MediaChoice {
        title: "Which disc?".into(),
        options: vec!["Disc 1".into(), "Disc 2".into()],
    });
    let out = room.press(&[PadAction::Down, PadAction::Confirm]);
    assert_eq!(out.hooks, [LivingRoomHook::MediaChosen(1)]);

    room.shell.living_room.open_recovery(Recovery::MediaChoice {
        title: "Which disc?".into(),
        options: vec!["Disc 1".into()],
    });
    let out = room.press(&[PadAction::Back]);
    assert_eq!(out.hooks, [LivingRoomHook::MediaCancelled]);
    assert_eq!(room.screen(), Screen::Home);
}

/// `/games` holds a folder and a game file.
struct Tree;

impl FolderSource for Tree {
    fn roots(&self) -> Vec<FolderEntry> {
        vec![entry("/games", true)]
    }

    fn list(&self, dir: &Path) -> Vec<FolderEntry> {
        match dir.to_str() {
            Some("/games") => vec![entry("/games/sega", true), entry("/games/a.md", false)],
            _ => Vec::new(),
        }
    }
}

fn entry(path: &str, folder: bool) -> FolderEntry {
    FolderEntry {
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        path: PathBuf::from(path),
        folder,
    }
}

#[test]
fn first_run_picks_a_language_then_a_folder_with_the_pad_browser() {
    let mut room = Room::new(Vec::new());
    room.shell.living_room.set_folder_source(Box::new(Tree));
    room.shell
        .living_room
        .open_recovery(Recovery::FirstRun(FirstRunStep::Language));
    room.pass(&[]);

    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(
        out.commands,
        [ShellCommand::SetLanguage(top_i18n::LanguageSetting::Auto)]
    );
    assert_eq!(
        room.shell.living_room.recovery(),
        Some(&Recovery::FirstRun(FirstRunStep::Folders))
    );

    room.press(&[PadAction::Confirm]);
    assert_eq!(
        room.screen(),
        Screen::Folders,
        "the pad browser, never the OS picker"
    );
    // The places: one root. Enter it; its rows are Use, Up and the folder
    // (files are hidden while choosing a folder).
    room.press(&[PadAction::Confirm]);
    room.press(&[PadAction::Down, PadAction::Down]);
    let out = room.press(&[PadAction::Down]);
    assert!(out.hooks.is_empty());
    assert_eq!(
        room.target(),
        at(ShelfKey::Choices, ItemKey::Choice(2)),
        "the list stops at its last row"
    );
    // Back goes up to the places, on the row that was left.
    room.press(&[PadAction::Back]);
    assert_eq!(room.screen(), Screen::Folders);
    assert_eq!(room.target(), at(ShelfKey::Choices, ItemKey::Choice(0)));
    room.press(&[PadAction::Confirm]);
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(
        out.hooks,
        [LivingRoomHook::UseFolder {
            purpose: FolderPurpose::LibraryFolder,
            path: PathBuf::from("/games"),
        }]
    );
    assert_eq!(
        room.shell.living_room.recovery(),
        Some(&Recovery::FirstRun(FirstRunStep::Pads))
    );
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.hooks, [LivingRoomHook::FirstRunDone]);
    assert_eq!(room.screen(), Screen::Home);
}

#[test]
fn choosing_another_file_lists_files_and_opens_one() {
    let mut room = Room::new(library());
    room.shell.living_room.set_folder_source(Box::new(Tree));
    room.pass(&[]);
    room.shell.living_room.open_recovery(Recovery::LaunchError {
        game: None,
        message: "The file is damaged.".into(),
    });
    room.pass(&[]);
    room.press(&[PadAction::Confirm]);
    assert_eq!(room.screen(), Screen::Folders);
    // Places → /games: Up, sega/, a.md.
    room.press(&[PadAction::Confirm, PadAction::Down, PadAction::Down]);
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(
        out.hooks,
        [LivingRoomHook::OpenFile(PathBuf::from("/games/a.md"))]
    );
    assert_eq!(room.screen(), Screen::Home);
    assert!(room.shell.living_room.recovery().is_none());
}

/// The focus the living room draws is the one the tree reports, and the
/// layout keeps the 10-foot minimums inside the safe area.
fn check(room: &Room, tree: &TreeUpdate, scene: &str) {
    let report = room.shell.living_room.report();
    let focused: Vec<_> = report.targets.iter().filter(|run| run.focused).collect();
    assert_eq!(focused.len(), 1, "{scene}: one focused target");
    let node = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .map(|(_, node)| node)
        .unwrap_or_else(|| panic!("{scene}: the tree's focus is not in the tree"));
    assert_eq!(
        node.label(),
        Some(focused[0].label.as_str()),
        "{scene}: the tree's focus and the ring disagree"
    );
    let safe = report.safe.expand(0.5);
    let unit = report.unit;
    for run in &report.texts {
        assert!(
            run.size >= MIN_BODY / UiScale::MIN - 0.01,
            "{scene}: {:?} is {} reference pixels: under {MIN_BODY} at the smallest scale",
            run.words,
            run.size
        );
        assert!(
            safe.contains_rect(run.rect),
            "{scene}: {:?} leaves the safe area",
            run.words
        );
    }
    for target in &report.targets {
        assert!(
            target.rect.width().min(target.rect.height()) >= MIN_TARGET * unit / UiScale::MIN - 0.5,
            "{scene}: {:?} is {:?}",
            target.label,
            target.rect
        );
        assert!(
            safe.contains_rect(target.rect),
            "{scene}: {:?} leaves the safe area at {:?}",
            target.label,
            target.rect
        );
    }
}

#[test]
fn every_screen_meets_the_ten_foot_rules_and_agrees_with_the_tree() {
    let mut room = Room::new(library());
    room.shell.living_room.set_folder_source(Box::new(Tree));
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "home");
    let (_, tree) = room.pass(&[PadAction::Confirm]);
    let (_, tree2) = room.pass(&[]);
    assert_eq!(room.screen(), Screen::Game(GameId(3)));
    check(&room, &tree, "game page, pass with the press");
    check(&room, &tree2, "game page");
    room.pass(&[PadAction::Back]);
    room.shell.living_room.open_recovery(Recovery::MissingBios {
        system: "Mega CD".into(),
        detail: "It looks for us_scd2_9306.bin (SHA-1 5adb6c3a…).".into(),
    });
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "missing BIOS");
    let (_, tree) = room.pass(&[PadAction::Confirm]);
    assert_eq!(room.screen(), Screen::Folders);
    check(&room, &tree, "folder browser");
}

#[test]
fn the_smallest_scale_still_meets_the_minimums() {
    let mut room = Room::new(library());
    room.scale = UiScale::new(UiScale::MIN);
    let (_, tree) = room.pass(&[]);
    let report = room.shell.living_room.report();
    assert!((report.unit - UiScale::MIN).abs() < 1e-3);
    for run in &report.texts {
        assert!(run.size * report.unit >= MIN_BODY - 0.01, "{:?}", run.words);
    }
    for target in &report.targets {
        assert!(
            target.rect.width().min(target.rect.height()) >= MIN_TARGET - 0.5,
            "{:?} is {:?}",
            target.label,
            target.rect
        );
    }
    check(&room, &tree, "home at the smallest scale");
}
