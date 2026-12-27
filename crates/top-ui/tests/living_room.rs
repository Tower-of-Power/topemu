// SPDX-License-Identifier: MPL-2.0
//! The living room driven by a pad alone (UX-D2, UX-D3, ADR-0024): every
//! pass below receives only `UiEvent::PadAction`s, and the tests read what
//! the living room asks of the host, where its focus is, what the
//! accessibility tree reports and what the 10-foot measures are. A game in
//! front plays through `Shell::show_living_room_game`, whose quick menu the
//! host's session flow holds open (UX-A4); the tests play that host.
use std::{
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use egui::accesskit::TreeUpdate;
use top_host_api::Ratio;
use top_ui::{
    PadAction, PadActionEvent, PadDeviceId, PadGlyphSet, UiBridge, UiEvent, UiInput,
    game_list::{CartridgeDetails, Game, GameId, LastPlayed, System},
    layout_scale::{MIN_BODY, MIN_TARGET, UiScale},
    living_room::{
        DisplayModel, DisplayOption, FirstRunStep, FolderEntry, FolderPurpose, FolderSource,
        ItemKey, LivingRoomHook, LivingRoomModel, LivingRoomOutput, PageAction, QuickAction,
        QuickPanel, Recovery, Screen, ShelfKey, Target,
    },
    save_thumbnails::{LatestSave, RecentSave},
    settings::{AssignedPad, PlayerCard},
    shell::{
        Audience, GameVideo, QuickMenuModel, RunningGame, SLOT_COUNT, SavedSlot, Shell,
        ShellCommand, ShellModel, ShellOutput, SlotNumber, SlotThumbnail,
    },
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
    /// The game running behind the living room, as the host says.
    running: Option<GameId>,
}

/// What the host says of a game in front, played in the living room.
#[derive(Clone, Copy)]
struct Front<'a> {
    game: GameId,
    /// The session flow's quick menu, while it holds it open.
    menu: Option<QuickMenuModel>,
    slots: &'a [Option<SavedSlot<'a>>; SLOT_COUNT],
    players: &'a [PlayerCard],
    display: DisplayModel<'a>,
}

const NO_SLOTS: [Option<SavedSlot<'static>>; SLOT_COUNT] = [None; SLOT_COUNT];

impl Front<'static> {
    fn new(game: u64) -> Self {
        Self {
            game: GameId(game),
            menu: None,
            slots: &NO_SLOTS,
            players: &[],
            display: DisplayModel::default(),
        }
    }
}

/// The session acknowledged the pause; no save waits.
const READY: Option<QuickMenuModel> = Some(QuickMenuModel {
    ready: true,
    save_queued: false,
});

fn pad_events(actions: &[PadAction], device: PadDeviceId) -> Vec<UiEvent> {
    actions
        .iter()
        .map(|&action| {
            UiEvent::PadAction(PadActionEvent {
                device,
                glyphs: PadGlyphSet::Xbox,
                action,
                repeat: false,
                pressed: true,
            })
        })
        .collect()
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
            running: None,
        }
    }

    fn input(&mut self) -> UiInput {
        self.tick += 1;
        UiInput {
            size: [1920, 1080],
            scale: 1.,
            time: f64::from(self.tick) / 60.,
            focused: true,
        }
    }

    /// One pass of a game in front with these presses from controller 0.
    fn play(
        &mut self,
        front: Front<'_>,
        actions: &[PadAction],
    ) -> (ShellOutput, LivingRoomOutput, TreeUpdate) {
        self.play_as(front, actions, PadDeviceId(0))
    }

    /// One pass of a game in front with these presses from `device`.
    fn play_as(
        &mut self,
        front: Front<'_>,
        actions: &[PadAction],
        device: PadDeviceId,
    ) -> (ShellOutput, LivingRoomOutput, TreeUpdate) {
        let model = ShellModel {
            game: Some(RunningGame {
                id: front.game,
                paused: front.menu.is_some(),
                slot_ready: true,
                debug_stop: false,
                video: Some(GameVideo {
                    aspect: Ratio {
                        numerator: 4,
                        denominator: NonZeroU64::new(3).expect("three"),
                    },
                    native_height: 224,
                }),
                slots: front.slots,
            }),
            audience: Audience::Player,
            quick_menu: front.menu,
            ..ShellModel::default()
        };
        let living = LivingRoomModel {
            scale: self.scale,
            running: Some(front.game),
            players: front.players,
            display: front.display,
            ..LivingRoomModel::default()
        };
        let input = self.input();
        let shell = &mut self.shell;
        let mut output = None;
        let mut frame = self.bridge.run(input, pad_events(actions, device), |ui| {
            output = Some(shell.show_living_room_game(ui, model, &living));
        });
        frame.textures.clear();
        let (shell_output, living_output) = output.expect("the game drew");
        (
            shell_output,
            living_output,
            frame.accessibility.expect("an accessibility tree"),
        )
    }

    /// Presses Down in the quick menu's actions until `action` has the
    /// focus.
    fn reach(&mut self, front: Front<'_>, action: QuickAction) {
        for _ in 0..QuickAction::ALL.len() {
            if self.target() == quick_at(action) {
                return;
            }
            self.play(front, &[PadAction::Down]);
        }
        assert_eq!(self.target(), quick_at(action), "{action:?} is not listed");
    }

    fn quick_panel(&self) -> Option<QuickPanel> {
        self.shell.living_room.quick_panel()
    }

    /// Whether the last pass drew a run of text holding `words`.
    fn says(&self, words: &str) -> bool {
        self.shell
            .living_room
            .report()
            .texts
            .iter()
            .any(|run| run.words.contains(words))
    }

    /// One pass with these pad presses.
    fn pass(&mut self, actions: &[PadAction]) -> (LivingRoomOutput, TreeUpdate) {
        let model = LivingRoomModel {
            scale: self.scale,
            running: self.running,
            ..LivingRoomModel::default()
        };
        let input = self.input();
        let shell = &mut self.shell;
        let mut output = None;
        let mut frame = self
            .bridge
            .run(input, pad_events(actions, PadDeviceId(0)), |ui| {
                output = Some(shell.show_living_room(ui, &model));
            });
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
}

#[allow(clippy::unnecessary_wraps)] // Matches `Room::target() -> Option<Target>`.
fn at(shelf: ShelfKey, item: ItemKey) -> Option<Target> {
    Some(Target { shelf, item })
}

fn game_at(shelf: ShelfKey, id: u64) -> Option<Target> {
    at(shelf, ItemKey::Game(GameId(id)))
}

fn quick_at(action: QuickAction) -> Option<Target> {
    at(ShelfKey::Menu, ItemKey::Quick(action))
}

fn slot(number: u8) -> SlotNumber {
    SlotNumber::new(number).expect("a slot number")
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
        find_disc: false,
        start_without: false,
    });
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::Launch(GameId(2))], "Try again");

    room.shell.living_room.open_recovery(Recovery::LaunchError {
        game: Some(GameId(2)),
        message: "The save file does not fit.".into(),
        find_disc: false,
        start_without: true,
    });
    let out = room.press(&[PadAction::Down, PadAction::Confirm]);
    assert_eq!(out.hooks, [LivingRoomHook::StartWithout]);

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

#[test]
fn a_moved_disc_is_searched_for_and_cancelled_by_pad() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.shell.living_room.open_recovery(Recovery::LaunchError {
        game: Some(GameId(2)),
        message: "Disc 1 could not be found.".into(),
        find_disc: true,
        start_without: false,
    });
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.hooks, [LivingRoomHook::FindDisc]);

    for percent in ["10%", "20%"] {
        room.shell
            .living_room
            .set_working("Searching".into(), percent.into());
        room.pass(&[]);
        assert_eq!(room.screen(), Screen::Recovery);
    }
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.hooks, [LivingRoomHook::RecoveryClosed], "Cancel");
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
        find_disc: false,
        start_without: false,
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
        .map_or_else(
            || panic!("{scene}: the tree's focus is not in the tree"),
            |(_, node)| node,
        );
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

#[test]
#[allow(clippy::too_many_lines)] // One journey, from Home to the game and back.
fn a_pad_alone_plays_saves_a_state_and_goes_back_home() {
    let mut room = Room::new(library());
    room.pass(&[]);
    room.press(&[PadAction::Down, PadAction::Right, PadAction::Confirm]);
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::Launch(GameId(2))]);

    // The game plays in front: Guide asks the host's flow for the menu.
    let mut front = Front::new(2);
    let (shell, ..) = room.play(front, &[]);
    assert!(shell.commands.is_empty());
    assert_eq!(room.quick_panel(), None);
    let (shell, ..) = room.play(front, &[PadAction::QuickMenu]);
    assert_eq!(shell.commands, [ShellCommand::OpenQuickMenu]);

    // Until the session acknowledges the pause, the menu only says so.
    front.menu = Some(QuickMenuModel::default());
    room.play(front, &[]);
    assert_eq!(room.quick_panel(), Some(QuickPanel::Root));
    assert_eq!(room.target(), None, "nothing to choose while pausing");
    assert!(room.says("Pausing"));

    front.menu = READY;
    let (_, _, tree) = room.play(front, &[]);
    assert_eq!(room.target(), quick_at(QuickAction::Resume));
    assert!(room.says("Beta"));
    check(&room, &tree, "quick menu");

    room.reach(front, QuickAction::States);
    room.play(front, &[PadAction::Confirm]);
    assert_eq!(room.quick_panel(), Some(QuickPanel::States));
    assert_eq!(
        room.target(),
        at(ShelfKey::States, ItemKey::Slot(slot(1))),
        "the carousel opens on the selected slot"
    );
    let (_, _, tree) = room.play(front, &[PadAction::Right]);
    check(&room, &tree, "save states");
    let (shell, living, _) = room.play(front, &[PadAction::Confirm]);
    assert_eq!(shell.commands, [ShellCommand::SaveSlot(slot(2))]);
    assert!(living.hooks.is_empty());
    assert_eq!(
        room.quick_panel(),
        Some(QuickPanel::States),
        "the menu stays"
    );

    // The host queues the save until the game runs again (UX-A3).
    front.menu = Some(QuickMenuModel {
        ready: true,
        save_queued: true,
    });
    room.play(front, &[]);
    assert!(room.says("Saves on resume"));
    room.play(front, &[PadAction::Back]);
    assert_eq!(room.quick_panel(), Some(QuickPanel::Root));
    assert_eq!(
        room.target(),
        quick_at(QuickAction::States),
        "Back lands on the action that opened the panel"
    );
    assert!(room.says("Slot 2 saves when the game resumes"));

    room.reach(front, QuickAction::BackHome);
    let (shell, ..) = room.play(front, &[PadAction::Confirm]);
    assert_eq!(shell.commands, [ShellCommand::BackToLibrary]);
    assert_eq!(room.quick_panel(), None);
    assert_eq!(room.screen(), Screen::Home);
    assert_eq!(
        room.target(),
        game_at(ShelfKey::System(System::MegaDrive), 2),
        "Home is as the player left it"
    );

    // The game waits behind Home: Guide, or the page's Resume, brings it
    // back.
    room.running = Some(GameId(2));
    let (out, _) = room.pass(&[]);
    assert!(out.commands.is_empty());
    assert!(room.says("Back to game"));
    let (out, _) = room.pass(&[PadAction::QuickMenu]);
    assert_eq!(out.commands, [ShellCommand::ReturnToGame]);
    room.press(&[PadAction::Confirm]);
    assert_eq!(room.screen(), Screen::Game(GameId(2)));
    assert_eq!(
        room.target(),
        at(ShelfKey::Actions, ItemKey::Action(PageAction::Resume)),
        "a running game's page offers Resume, not Play"
    );
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.commands, [ShellCommand::ReturnToGame]);
}

#[test]
#[allow(clippy::too_many_lines)] // Every way out of the menu, in order.
fn the_quick_menu_resumes_loads_and_asks_before_quitting() {
    let pixels = vec![40_u8; 8 * 6 * 3];
    let mut slots: [Option<SavedSlot<'_>>; SLOT_COUNT] = [None; SLOT_COUNT];
    slots[2] = Some(SavedSlot {
        label: "Slot 3",
        saved: Some("Today 20:00"),
        field: 9,
        thumbnail: SlotThumbnail::from_rgb([8, 6], &pixels),
    });
    let mut room = Room::new(library());
    room.pass(&[]);
    let front = Front {
        menu: READY,
        slots: &slots,
        ..Front::new(1)
    };
    let closed = Front {
        menu: None,
        ..front
    };

    // Resume, Back and Guide all play on.
    for press in [PadAction::Confirm, PadAction::Back, PadAction::QuickMenu] {
        room.play(front, &[]);
        assert_eq!(room.target(), quick_at(QuickAction::Resume));
        let (shell, ..) = room.play(front, &[press]);
        assert_eq!(shell.commands, [ShellCommand::CloseQuickMenu], "{press:?}");
        assert_eq!(room.quick_panel(), None, "{press:?}");
        room.play(closed, &[]);
    }

    // Guide resumes from a panel too; Back only steps out of it.
    room.play(front, &[]);
    room.reach(front, QuickAction::Display);
    room.play(front, &[PadAction::Confirm]);
    assert_eq!(room.quick_panel(), Some(QuickPanel::Display));
    let (shell, ..) = room.play(front, &[PadAction::QuickMenu]);
    assert_eq!(shell.commands, [ShellCommand::CloseQuickMenu]);
    assert_eq!(room.quick_panel(), None);
    room.play(closed, &[]);

    // West on a held slot loads it and plays.
    room.play(front, &[]);
    room.reach(front, QuickAction::States);
    room.play(front, &[PadAction::Confirm]);
    room.play(front, &[PadAction::Right, PadAction::Right]);
    assert_eq!(room.target(), at(ShelfKey::States, ItemKey::Slot(slot(3))));
    assert!(room.says("Today 20:00"));
    let (shell, ..) = room.play(front, &[PadAction::Details]);
    assert_eq!(
        shell.commands,
        [
            ShellCommand::LoadSlot(slot(3)),
            ShellCommand::CloseQuickMenu
        ]
    );
    room.play(closed, &[]);

    // Quit game asks first, on Keep playing.
    room.play(front, &[]);
    assert!(room.says("Slot 3 · Today 20:00"), "the session card's slot");
    room.reach(front, QuickAction::QuitGame);
    let (_, _, tree) = room.play(front, &[PadAction::Confirm]);
    assert_eq!(room.quick_panel(), Some(QuickPanel::Quit));
    assert_eq!(room.target(), at(ShelfKey::Choices, ItemKey::Choice(1)));
    let (_, _, tree2) = room.play(front, &[]);
    check(&room, &tree, "quit question, pass with the press");
    check(&room, &tree2, "quit question");
    let (shell, ..) = room.play(front, &[PadAction::Confirm]);
    assert!(shell.commands.is_empty(), "Keep playing");
    assert_eq!(room.quick_panel(), Some(QuickPanel::Root));
    assert_eq!(room.target(), quick_at(QuickAction::QuitGame));
    room.play(front, &[PadAction::Confirm]);
    room.play(front, &[PadAction::Up]);
    let (shell, ..) = room.play(front, &[PadAction::Confirm]);
    assert_eq!(shell.commands, [ShellCommand::CloseGame]);
    assert_eq!(room.quick_panel(), None);
    assert_eq!(room.screen(), Screen::Home);
}

#[test]
#[allow(clippy::too_many_lines)] // Both panels, press by press.
fn controllers_and_display_change_the_running_game() {
    use top_gfx::hdr::AutoHdrMode;
    use top_ui::settings::{HdrEdit, SettingsEdit};
    let players = [
        PlayerCard {
            port: 0,
            slot: Some(0),
            pad: Some(AssignedPad {
                id: PadDeviceId(0),
                slot: 0,
                name: "Arcade stick".into(),
                connected: true,
                glyphs: PadGlyphSet::Xbox,
            }),
            active: false,
        },
        PlayerCard {
            port: 1,
            slot: Some(1),
            pad: None,
            active: false,
        },
    ];
    let mut room = Room::new(library());
    room.pass(&[]);
    let front = Front {
        menu: READY,
        players: &players,
        display: DisplayModel {
            integer_scaling: false,
            shader: Some("Scanlines"),
            auto_hdr: Some(AutoHdrMode::Balanced),
            hdr_game: None,
            hdr_note: Some("SDR fallback"),
        },
        ..Front::new(3)
    };
    room.play(front, &[]);
    room.reach(front, QuickAction::Controllers);
    room.play(front, &[PadAction::Confirm]);
    let (_, _, tree) = room.play(front, &[]);
    assert_eq!(room.quick_panel(), Some(QuickPanel::Controllers));
    assert_eq!(room.target(), at(ShelfKey::Assign, ItemKey::Player(0)));
    assert!(room.says("Arcade stick"));
    check(&room, &tree, "controllers");

    // "Use this controller" names the controller that pressed it.
    let (shell, living, _) = room.play_as(front, &[PadAction::Confirm], PadDeviceId(7));
    assert!(shell.commands.is_empty());
    assert_eq!(
        living.hooks,
        [LivingRoomHook::AssignPad {
            port: 0,
            device: PadDeviceId(7),
        }]
    );
    room.play(front, &[PadAction::Down]);
    assert_eq!(room.target(), at(ShelfKey::Swap, ItemKey::Player(0)));
    let (_, living, _) = room.play(front, &[PadAction::Confirm]);
    assert_eq!(living.hooks, [LivingRoomHook::SwapPlayers(0, 1)]);
    room.play(front, &[PadAction::Right]);
    let (_, living, _) = room.play(front, &[PadAction::Confirm]);
    assert_eq!(living.hooks, [LivingRoomHook::SwapPlayers(1, 0)]);
    room.play(front, &[PadAction::Back]);
    assert_eq!(room.target(), quick_at(QuickAction::Controllers));

    room.reach(front, QuickAction::Display);
    room.play(front, &[PadAction::Confirm]);
    let (_, _, tree) = room.play(front, &[]);
    assert_eq!(room.quick_panel(), Some(QuickPanel::Display));
    assert_eq!(
        room.target(),
        at(
            ShelfKey::Options,
            ItemKey::Display(DisplayOption::IntegerScaling)
        )
    );
    assert!(room.says("Scanlines"));
    check(&room, &tree, "display");
    let (shell, ..) = room.play(front, &[PadAction::Confirm]);
    assert_eq!(shell.commands, [ShellCommand::SetIntegerScaling(true)]);
    room.play(front, &[PadAction::Down]);
    let (_, living, _) = room.play(front, &[PadAction::Right]);
    assert_eq!(
        living.hooks,
        [LivingRoomHook::CycleShader { forward: true }]
    );
    let (_, living, _) = room.play(front, &[PadAction::Left]);
    assert_eq!(
        living.hooks,
        [LivingRoomHook::CycleShader { forward: false }]
    );
    assert_eq!(
        room.target(),
        at(ShelfKey::Options, ItemKey::Display(DisplayOption::Shader)),
        "Left and Right change the preset, not the focus"
    );
    room.play(front, &[PadAction::Down]);
    let (_, living, tree) = room.play(front, &[PadAction::Left]);
    assert!(room.says("SDR fallback"));
    check(&room, &tree, "Auto HDR");
    assert_eq!(
        living.edits,
        [SettingsEdit::Hdr(HdrEdit::Mode(AutoHdrMode::Subtle))]
    );
    for action in [PadAction::Right, PadAction::Confirm] {
        let (_, living, _) = room.play(front, &[action]);
        assert_eq!(
            living.edits,
            [SettingsEdit::Hdr(HdrEdit::Mode(AutoHdrMode::Vivid))]
        );
    }
}
