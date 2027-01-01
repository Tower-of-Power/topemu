// SPDX-License-Identifier: MPL-2.0
//! The living room's Settings, Controllers and Search screens driven by a
//! pad alone (UX-D4, ADR-0024). Each pass receives `UiEvent::PadAction`s;
//! the harness stands in for the host: it fills `TvSettings` while
//! Settings or Controllers is in front and answers captures as the desktop
//! host does. The tests read what the screens ask of the host, where the
//! focus is, what the accessibility tree reports and the 10-foot measures.
use std::collections::BTreeMap;

use egui::accesskit::TreeUpdate;
use top_host_api::{OptionCategory, OptionDef, OptionSet, OptionValue};
use top_ui::{
    Key, Modifiers, PadAction, PadActionEvent, PadDeviceId, PadGlyphSet, UiBridge, UiEvent,
    UiInput,
    game_list::{CartridgeDetails, Game, GameId, System},
    layout_scale::{MIN_BODY, MIN_TARGET, SafeArea, UiScale},
    living_room::{
        ItemKey, LivingRoomHook, LivingRoomModel, LivingRoomOutput, MenuItem, NavSound, PageAction,
        Screen, ShelfKey, Target, TvSettings,
    },
    motion::MotionPreference,
    settings::{
        AssignedPad, BindingEdit, BindingRow, BindingTarget, Conflict, ConflictChoice,
        ControlsPage, Folder, LibraryFolders, MasterVolumePage, PlayerCard, PortBindings,
        SettingsEdit, SettingsModel, VideoPage, option_text,
    },
    shell::{Audience, Shell, ShellCommand},
};

const SYSTEMS: [System; 2] = [System::MegaDrive, System::MasterSystem];

fn game(id: u64, title: &str) -> Game {
    Game {
        id: GameId(id),
        title: title.into(),
        details: CartridgeDetails::default(),
        sha1: None,
        system: None,
        catalogue_system: System::MegaDrive,
        region: None,
        size_bytes: None,
        date_added: Some(1_734_000_000),
        favourite: false,
        last_played: None,
    }
}

/// By title, ignoring case: 1942, Alpha, Beta, Gamma, Zeta.
fn library() -> Vec<Game> {
    vec![
        game(1, "Alpha"),
        game(2, "Beta"),
        game(3, "Gamma"),
        game(4, "Zeta"),
        game(5, "1942"),
    ]
}

fn option(key: &str, label: &str, category: Option<&str>, values: &[&str]) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: String::new(),
        category: category.map(Into::into),
        values: values
            .iter()
            .map(|value| OptionValue {
                key: (*value).into(),
                label: value.to_uppercase(),
            })
            .collect(),
        default: values.first().copied().unwrap_or_default().into(),
        takes_effect_on_load: false,
        enhancement: None,
    }
}

/// A console schema with a player option in each tab, plus what the living
/// room must leave to the desktop: an advanced option, an accuracy
/// workaround and the guest diagnostics.
struct Schema {
    defs: Vec<OptionDef>,
}

impl OptionSet for Schema {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.defs
    }

    fn value(&self, _key: &str) -> Option<&str> {
        None
    }
}

const REGION: &str = "lr_test_region";
const DIAGNOSTICS: &str = "lr_test_guest_diagnostics";

fn schema() -> Schema {
    Schema {
        defs: vec![
            option(REGION, "Test region", None, &["auto", "us", "eu"]),
            option("md_board", "Test board", None, &["va0", "va1"]),
            option(DIAGNOSTICS, "Test diagnostics", None, &["off", "on"]),
            option("lr_test_hack", "Test hack", Some("hacks"), &["off", "on"]),
            option(
                "lr_test_filter",
                "Test filter",
                Some("video"),
                &["off", "on"],
            ),
            option("lr_test_pad", "Test pad", Some("controls"), &["3", "6"]),
        ],
    }
}

const BUTTONS: [&str; 5] = ["Up", "Down", "A", "B", "Start"];

fn bindings(title: &str, pad: u8) -> PortBindings {
    PortBindings {
        title: title.into(),
        device: None,
        rows: BUTTONS
            .iter()
            .map(|action| BindingRow {
                action: (*action).into(),
                controller: Some(format!("Controller {pad} {action}")),
                keyboard: None,
                ..BindingRow::default()
            })
            .collect(),
    }
}

fn controls() -> ControlsPage {
    ControlsPage {
        ports: vec![bindings("Port 1", 1), bindings("Port 2", 2)],
        players: vec![
            PlayerCard {
                port: 0,
                slot: Some(0),
                pad: Some(AssignedPad {
                    id: PadDeviceId(1),
                    slot: 0,
                    name: "Test pad".into(),
                    connected: true,
                    glyphs: PadGlyphSet::Xbox,
                }),
                active: true,
            },
            PlayerCard {
                port: 1,
                slot: Some(1),
                pad: None,
                active: false,
            },
        ],
        ..ControlsPage::default()
    }
}

struct Room {
    bridge: UiBridge,
    shell: Shell,
    tick: u32,
    schema: Schema,
    diagnostics: OptionDef,
    global: BTreeMap<String, String>,
    per_game: BTreeMap<String, BTreeMap<String, String>>,
    controls: ControlsPage,
    folders: LibraryFolders,
    video: VideoPage,
}

impl Room {
    fn new() -> Self {
        let mut shell = Shell::default();
        shell.library.set_games(library());
        let schema = schema();
        let diagnostics = schema
            .defs
            .iter()
            .find(|def| def.key == DIAGNOSTICS)
            .cloned()
            .expect("the diagnostics option");
        Self {
            bridge: UiBridge::default(),
            shell,
            tick: 0,
            schema,
            diagnostics,
            global: BTreeMap::new(),
            per_game: BTreeMap::new(),
            controls: controls(),
            folders: LibraryFolders {
                folders: vec![Folder {
                    path: "/games".into(),
                    status: "5 games".into(),
                    problem: false,
                }],
                ..LibraryFolders::default()
            },
            video: VideoPage {
                renderer: "Test renderer".into(),
                vsync: true,
                vsync_note: None,
                shader_file: None,
                ..VideoPage::default()
            },
        }
    }

    /// One pass with these events, the host's model filled first.
    fn run(&mut self, events: Vec<UiEvent>) -> (LivingRoomOutput, TreeUpdate) {
        self.tick += 1;
        let living_room = &self.shell.living_room;
        let system = living_room.settings_system();
        let settings = living_room.settings_shown().then(|| TvSettings {
            model: SettingsModel {
                options: &self.schema,
                running_options: None,
                systems: &SYSTEMS,
                game_system: None,
                video: Some(&self.video),
                guest_diagnostics: Some(&self.diagnostics),
                show_enhanced_psg: false,
                shared_console_note: None,
                shared_controls_note: None,
                system_note: None,
                global: &self.global,
                per_game: &self.per_game,
                running_game: None,
                integrity_mode: false,
                folders: None,
                library: Some(&self.folders),
                bios: None,
                controls: Some(&self.controls),
                hotkeys: None,
                cartridge: None,
                playback: None,
                solar_light: None,
                master_volume: Some(MasterVolumePage {
                    percent: 50,
                    muted: false,
                    readout: "50 %".into(),
                }),
                audio_output: None,
                audio_latency: None,
                save_diagnostic_logs: None,
                console_window: None,
                enhanced_psg_running: None,
                ngcd_card_prep: None,
                achievements: None,
                libretro: None,
                audience: Audience::Player,
            },
            system,
            motion: MotionPreference::FollowOs,
            scale: UiScale::DEFAULT,
            safe: SafeArea::TELEVISION,
        });
        let model = LivingRoomModel {
            settings: settings.as_ref(),
            ..LivingRoomModel::default()
        };
        let shell = &mut self.shell;
        let mut output = None;
        let mut frame = self.bridge.run(
            UiInput {
                size: [1920, 1080],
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

    /// One pass with these pad presses.
    fn pass(&mut self, actions: &[PadAction]) -> (LivingRoomOutput, TreeUpdate) {
        let events = actions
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
        self.run(events)
    }

    /// Presses each action in its own pass; returns everything they asked.
    fn press(&mut self, actions: &[PadAction]) -> LivingRoomOutput {
        let mut all = LivingRoomOutput::default();
        for action in actions {
            let (out, _) = self.pass(&[*action]);
            all.commands.extend(out.commands);
            all.hooks.extend(out.hooks);
            all.changes.extend(out.changes);
            all.edits.extend(out.edits);
            all.sounds.extend(out.sounds);
        }
        all
    }

    fn target(&self) -> Option<Target> {
        self.shell.living_room.focus().target()
    }

    fn screen(&self) -> Screen {
        self.shell.living_room.focus().screen()
    }

    fn query(&self) -> &str {
        self.shell.living_room.search_query()
    }

    /// The labels of the targets the last pass drew.
    fn labels(&self) -> Vec<String> {
        self.shell
            .living_room
            .report()
            .targets
            .iter()
            .map(|target| target.label.clone())
            .collect()
    }
}

#[allow(clippy::unnecessary_wraps)] // Matches `Room::target() -> Option<Target>`.
fn at(shelf: ShelfKey, index: usize) -> Option<Target> {
    Some(Target {
        shelf,
        item: ItemKey::Choice(index),
    })
}

#[allow(clippy::unnecessary_wraps)] // Matches `Room::target() -> Option<Target>`.
fn result(id: u64) -> Option<Target> {
    Some(Target {
        shelf: ShelfKey::Results,
        item: ItemKey::Game(GameId(id)),
    })
}

fn binding(edit: BindingEdit) -> Vec<SettingsEdit> {
    vec![SettingsEdit::Binding(edit)]
}

/// Exactly one target has the ring, the tree's focus is that target, and
/// the 10-foot sizes and the safe area hold.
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

/// From Home to the first game's page, then its Controllers action.
fn open_controllers(room: &mut Room) {
    room.pass(&[]);
    room.press(&[PadAction::Confirm]);
    assert!(matches!(room.screen(), Screen::Game(_)));
    let controllers = Some(Target {
        shelf: ShelfKey::Actions,
        item: ItemKey::Action(PageAction::Controllers),
    });
    for _ in 0..4 {
        if room.target() == controllers {
            break;
        }
        room.press(&[PadAction::Right]);
    }
    assert_eq!(room.target(), controllers);
    let out = room.press(&[PadAction::Confirm]);
    assert!(out.hooks.is_empty(), "no desktop fallback: {:?}", out.hooks);
    assert_eq!(room.screen(), Screen::Controllers(System::MegaDrive));
    // The host fills the controls for the console on the next pass.
    room.pass(&[]);
    assert_eq!(room.target(), at(ShelfKey::Players, 0));
}

#[test]
fn the_home_menu_opens_settings() {
    assert_eq!(
        MenuItem::all(false),
        [
            MenuItem::SwitchToDesktop,
            MenuItem::Settings,
            MenuItem::Quit
        ]
    );
    assert_eq!(MenuItem::Settings.command(), None);
    let mut room = Room::new();
    room.pass(&[]);
    room.press(&[PadAction::Menu]);
    assert_eq!(room.screen(), Screen::Menu);
    let out = room.press(&[PadAction::Down]);
    assert_eq!(out.sounds, [NavSound::Move]);
    assert_eq!(room.target(), at(ShelfKey::Choices, 1), "Settings second");
    let out = room.press(&[PadAction::Confirm]);
    assert!(out.commands.is_empty(), "{:?}", out.commands);
    assert_eq!(out.sounds, [NavSound::Select]);
    assert_eq!(room.screen(), Screen::Settings);
    let out = room.press(&[PadAction::Down]);
    assert_eq!(out.sounds, [NavSound::Move]);
    let out = room.press(&[PadAction::Back]);
    assert_eq!(out.sounds, [NavSound::Back]);
    assert_eq!(room.screen(), Screen::Home, "Back closes Settings");
}

#[test]
fn a_pad_assigns_swaps_and_resets_players() {
    let mut room = Room::new();
    open_controllers(&mut room);
    // The rows of player 1: Assign by pressing, Swap with player 2, Set
    // up all buttons, Test buttons, Reset to defaults, then the buttons.
    room.press(&[PadAction::Down]);
    assert_eq!(room.target(), at(ShelfKey::Rows, 0));
    room.press(&[PadAction::Confirm]);
    let living_room = &room.shell.living_room;
    assert_eq!(living_room.assigning_pad(), Some(0));
    // While it waits, a press is the answer: the focus stays.
    room.press(&[PadAction::Down]);
    assert_eq!(room.target(), at(ShelfKey::Rows, 0));
    // The host gives player 1 the pressed controller; the press that ended
    // the wait reaches the screen in the same pass and is swallowed.
    room.shell
        .living_room
        .finish_capture("Player 1 uses Controller 2.");
    let out = room.press(&[PadAction::Confirm]);
    assert!(out.edits.is_empty());
    let living_room = &room.shell.living_room;
    assert_eq!(living_room.assigning_pad(), None);
    assert_eq!(
        living_room.controls_message(),
        Some("Player 1 uses Controller 2.")
    );
    assert_eq!(room.target(), at(ShelfKey::Rows, 0));

    let out = room.press(&[PadAction::Down, PadAction::Confirm]);
    assert_eq!(out.edits, binding(BindingEdit::SwapPlayers(0, 1)));
    let out = room.press(&[PadAction::Down, PadAction::Down, PadAction::Down]);
    assert!(out.edits.is_empty());
    assert_eq!(room.target(), at(ShelfKey::Rows, 4));
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(out.edits, binding(BindingEdit::Reset(0)));

    // The shoulder buttons show player 2; Back returns to the cards, then
    // to the game page's Controllers action.
    room.press(&[PadAction::NextTab]);
    assert_eq!(room.target(), at(ShelfKey::Rows, 0));
    room.press(&[PadAction::Back]);
    assert_eq!(room.target(), at(ShelfKey::Players, 1));
    let out = room.press(&[PadAction::Confirm, PadAction::Down, PadAction::Confirm]);
    assert_eq!(out.edits, binding(BindingEdit::SwapPlayers(1, 0)));
    room.press(&[PadAction::Back, PadAction::Back]);
    assert!(matches!(room.screen(), Screen::Game(_)));
    assert_eq!(
        room.target(),
        Some(Target {
            shelf: ShelfKey::Actions,
            item: ItemKey::Action(PageAction::Controllers),
        })
    );
}

#[test]
fn a_pad_remaps_a_button_and_settles_the_conflict() {
    let mut room = Room::new();
    open_controllers(&mut room);
    // Down to the first button row: Up.
    room.press(&[PadAction::Down]);
    for _ in 0..5 {
        room.press(&[PadAction::Down]);
    }
    assert_eq!(room.target(), at(ShelfKey::Rows, 5));
    room.press(&[PadAction::Confirm]);
    assert_eq!(
        room.shell.living_room.capturing(),
        Some(BindingTarget { port: 0, row: 0 })
    );
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "controllers, waiting for a press");
    assert!(
        room.labels().iter().any(|label| label == "Up"),
        "the row waiting is still the focus"
    );

    // The host binds the press; it took the control from another row.
    room.shell.living_room.finish_capture("Binding updated.");
    room.controls.conflict = Some(Conflict {
        message: "Controller 1 South now presses Up. It no longer presses A.".into(),
        can_swap: true,
    });
    let out = room.press(&[PadAction::Confirm]);
    assert!(out.edits.is_empty(), "the capturing press is swallowed");
    assert_eq!(room.shell.living_room.capturing(), None);
    // Swap and Keep both lead the rows and take the focus.
    assert_eq!(room.target(), at(ShelfKey::Rows, 0));
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(
        out.edits,
        binding(BindingEdit::ResolveConflict(ConflictChoice::Swap))
    );
    room.controls.conflict = None;
    room.pass(&[]);

    // A conflict with nothing to hand over offers Keep both alone.
    room.controls.conflict = Some(Conflict {
        message: "Controller 1 South presses Up and A.".into(),
        can_swap: false,
    });
    room.pass(&[]);
    assert_eq!(room.target(), at(ShelfKey::Rows, 0));
    let out = room.press(&[PadAction::Confirm]);
    assert_eq!(
        out.edits,
        binding(BindingEdit::ResolveConflict(ConflictChoice::KeepBoth))
    );
    room.controls.conflict = None;
    room.pass(&[]);
}

#[test]
fn guided_setup_and_test_mode_take_every_press_until_guide() {
    let mut room = Room::new();
    open_controllers(&mut room);
    room.press(&[PadAction::Down, PadAction::Down, PadAction::Down]);
    assert_eq!(room.target(), at(ShelfKey::Rows, 2));
    room.press(&[PadAction::Confirm]);
    let living_room = &room.shell.living_room;
    assert!(living_room.guided_setup().is_some());
    assert_eq!(
        living_room.capturing(),
        Some(BindingTarget { port: 0, row: 0 })
    );
    room.shell.living_room.finish_capture("Up set.");
    room.press(&[PadAction::Confirm]);
    assert_eq!(
        room.shell.living_room.capturing(),
        Some(BindingTarget { port: 0, row: 1 })
    );
    // Guide stops; the buttons already set stay set.
    room.press(&[PadAction::QuickMenu]);
    let living_room = &room.shell.living_room;
    assert!(living_room.guided_setup().is_none());
    assert_eq!(living_room.capturing(), None);
    assert!(living_room.controls_message().is_some());
    assert_eq!(room.target(), at(ShelfKey::Rows, 2));

    room.press(&[PadAction::Down, PadAction::Confirm]);
    assert!(room.shell.living_room.testing_controls());
    let out = room.press(&[PadAction::Up, PadAction::Back, PadAction::Confirm]);
    assert!(out.edits.is_empty());
    assert_eq!(room.target(), at(ShelfKey::Rows, 3));
    assert_eq!(room.screen(), Screen::Controllers(System::MegaDrive));
    room.press(&[PadAction::QuickMenu]);
    assert!(!room.shell.living_room.testing_controls());
    room.press(&[PadAction::Up]);
    assert_eq!(room.target(), at(ShelfKey::Rows, 2));
}

#[test]
fn a_pad_searches_with_the_on_screen_keyboard() {
    let mut room = Room::new();
    room.pass(&[]);
    let home = room.target();
    room.press(&[PadAction::Search]);
    assert_eq!(room.screen(), Screen::Search);
    assert_eq!(room.target(), at(ShelfKey::Keys(0), 0));

    // A, then L: "AL" leaves Alpha.
    room.press(&[PadAction::Down, PadAction::Confirm]);
    assert_eq!(room.query(), "A");
    room.press(&[PadAction::Down, PadAction::Right, PadAction::Confirm]);
    assert_eq!(room.query(), "AL");
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "search, one result");
    assert!(room.labels().iter().any(|label| label == "Alpha"));
    assert!(!room.labels().iter().any(|label| label == "Beta"));
    // West deletes the last letter.
    room.press(&[PadAction::Details]);
    assert_eq!(room.query(), "A");
    // The Delete key, two rows down: the column is kept.
    room.press(&[PadAction::Down, PadAction::Down]);
    assert_eq!(room.target(), at(ShelfKey::Keys(4), 1));
    room.press(&[PadAction::Confirm]);
    assert_eq!(room.query(), "");
    // North types a space, Clear empties the query.
    room.press(&[PadAction::Up, PadAction::Confirm, PadAction::Search]);
    assert_eq!(room.query(), "V ");
    room.press(&[PadAction::Down, PadAction::Right, PadAction::Confirm]);
    assert_eq!(room.query(), "");

    // "ET": Beta and Zeta. Right past Done moves to the results.
    room.press(&[PadAction::Up, PadAction::Up]);
    assert_eq!(room.target(), at(ShelfKey::Keys(2), 2));
    room.press(&[PadAction::Up, PadAction::Right, PadAction::Right]);
    assert_eq!(room.target(), at(ShelfKey::Keys(1), 4));
    room.press(&[PadAction::Confirm]);
    room.press(&[PadAction::Down]);
    assert_eq!(room.target(), at(ShelfKey::Keys(2), 4));
    for _ in 0..5 {
        room.press(&[PadAction::Right]);
    }
    assert_eq!(room.target(), at(ShelfKey::Keys(2), 9));
    room.press(&[PadAction::Confirm]);
    assert_eq!(room.query(), "ET");
    room.press(&[PadAction::Right]);
    assert_eq!(room.target(), result(2));
    room.press(&[PadAction::Down]);
    assert_eq!(room.target(), result(4));
    // Left returns to the key it left from.
    room.press(&[PadAction::Left]);
    assert_eq!(room.target(), at(ShelfKey::Keys(2), 9));

    // Confirm on a result opens the game's page, never the game.
    room.press(&[PadAction::Right]);
    let out = room.press(&[PadAction::Confirm]);
    assert!(out.commands.is_empty());
    assert_eq!(room.screen(), Screen::Game(GameId(2)));
    // Back returns to the result, then the keyboard, then Home's tile.
    room.press(&[PadAction::Back]);
    assert_eq!(room.screen(), Screen::Search);
    assert_eq!(room.target(), result(2));
    room.press(&[PadAction::Back]);
    assert_eq!(room.target(), at(ShelfKey::Keys(2), 9));
    room.press(&[PadAction::Back]);
    assert_eq!(room.screen(), Screen::Home);
    assert_eq!(room.target(), home);
}

#[test]
fn the_triggers_jump_to_the_next_letter() {
    let mut room = Room::new();
    room.pass(&[]);
    room.press(&[PadAction::Search]);
    // 1942 is filed under #, then Alpha, Beta, Gamma, Zeta.
    room.press(&[PadAction::PageNext]);
    assert_eq!(room.target(), result(5));
    assert_eq!(room.shell.living_room.search_letter(), Some('#'));
    room.press(&[PadAction::PageNext, PadAction::PageNext]);
    assert_eq!(room.target(), result(2));
    assert_eq!(room.shell.living_room.search_letter(), Some('B'));
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "search, letter pill");
    room.press(&[PadAction::PagePrev]);
    assert_eq!(room.target(), result(1));
    assert_eq!(room.shell.living_room.search_letter(), Some('A'));
    // Any other press puts the pill away.
    room.press(&[PadAction::Down]);
    assert_eq!(room.shell.living_room.search_letter(), None);
    assert_eq!(room.target(), result(2));
    room.press(&[PadAction::PageNext]);
    assert_eq!(room.target(), result(3));
    room.press(&[PadAction::PageNext, PadAction::PageNext]);
    assert_eq!(room.target(), result(4), "the last letter stays");
}

#[test]
fn a_keyboard_types_into_search() {
    let mut room = Room::new();
    room.pass(&[]);
    room.press(&[PadAction::Search]);
    room.run(vec![UiEvent::Text("gam".into())]);
    assert_eq!(room.query(), "gam");
    let backspace = UiEvent::Key {
        key: Key::Backspace,
        physical_key: Some(Key::Backspace),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
    };
    room.run(vec![backspace]);
    assert_eq!(
        room.query(),
        "ga",
        "Backspace deletes instead of going back"
    );
    assert_eq!(room.screen(), Screen::Search);
    room.run(vec![UiEvent::Text("mma".into())]);
    room.press(&[
        PadAction::Down,
        PadAction::Down,
        PadAction::Down,
        PadAction::Down,
    ]);
    room.press(&[PadAction::Right, PadAction::Right, PadAction::Right]);
    let out = room.press(&[PadAction::Confirm]);
    assert!(out.commands.is_empty());
    assert_eq!(room.target(), result(3));
}

#[test]
fn pad_changes_auto_hdr_and_calibration_on_the_video_page() {
    use top_gfx::hdr::AutoHdrMode;
    use top_ui::settings::HdrEdit;
    let mut room = Room::new();
    room.pass(&[]);
    room.shell.living_room.open_settings();
    room.pass(&[]);
    room.press(&[PadAction::Down, PadAction::Down, PadAction::Right]);
    let out = room.press(&[
        PadAction::Down,
        PadAction::Right,
        PadAction::Down,
        PadAction::Right,
        PadAction::Down,
        PadAction::Right,
    ]);
    assert_eq!(
        out.edits,
        [
            SettingsEdit::Hdr(HdrEdit::Mode(AutoHdrMode::Subtle)),
            SettingsEdit::Hdr(HdrEdit::PaperWhite(Some(80))),
            SettingsEdit::Hdr(HdrEdit::Peak(Some(300))),
        ]
    );
    room.video.hdr.mode = AutoHdrMode::Vivid;
    room.video.hdr_note = Some("SDR fallback".into());
    room.press(&[PadAction::Up, PadAction::Up]);
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "settings, Auto HDR");
    let out = room.press(&[PadAction::Right]);
    assert_eq!(
        out.edits,
        [SettingsEdit::Hdr(HdrEdit::Mode(AutoHdrMode::Off))]
    );
}

#[test]
fn settings_change_live_from_a_pad_without_developer_rows() {
    let mut room = Room::new();
    room.pass(&[]);
    room.shell.living_room.open_settings();
    room.pass(&[]);
    assert_eq!(room.screen(), Screen::Settings);
    // Pages: Library, Audio, Video, Display, Mega Drive, Master System.
    assert_eq!(room.target(), at(ShelfKey::Pages, 0));

    // Audio: the volume steps by five.
    let out = room.press(&[PadAction::Down, PadAction::Right, PadAction::Right]);
    assert_eq!(out.edits, vec![SettingsEdit::MasterVolume(55)]);
    let out = room.press(&[PadAction::Left, PadAction::Down, PadAction::Confirm]);
    assert_eq!(
        out.edits,
        vec![
            SettingsEdit::MasterVolume(45),
            SettingsEdit::AudioMuted(true)
        ]
    );

    // Display: size, margins, motion and language apply at once.
    room.press(&[PadAction::Back, PadAction::Down, PadAction::Down]);
    assert_eq!(room.target(), at(ShelfKey::Pages, 3));
    let out = room.press(&[
        PadAction::Right,
        PadAction::Right,
        PadAction::Down,
        PadAction::Right,
        PadAction::Down,
        PadAction::Right,
        PadAction::Down,
        PadAction::Right,
    ]);
    assert_eq!(
        out.hooks,
        vec![
            LivingRoomHook::SetUiScale(110),
            LivingRoomHook::SetSafeArea(6),
            LivingRoomHook::SetMotion(MotionPreference::Full),
        ]
    );
    assert!(matches!(
        out.commands.as_slice(),
        [ShellCommand::SetLanguage(_)]
    ));
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "settings, display page");

    // Mega Drive: General holds the region alone.
    room.press(&[PadAction::Back, PadAction::Down]);
    assert_eq!(
        room.shell.living_room.settings_system(),
        Some(System::MegaDrive)
    );
    room.pass(&[]);
    room.press(&[PadAction::Right]);
    assert_eq!(room.target(), at(ShelfKey::Rows, 0));
    let out = room.press(&[PadAction::Right]);
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].key, REGION);
    assert_eq!(out.changes[0].game, None);
    assert_eq!(out.changes[0].value.as_deref(), Some("us"));
    room.press(&[PadAction::Down]);
    assert_eq!(room.target(), at(ShelfKey::Rows, 0), "one row only");
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "settings, console page");
    let labels = room.labels();
    for hidden in ["md_board", DIAGNOSTICS, "lr_test_hack"] {
        let def = room
            .schema
            .defs
            .iter()
            .find(|def| def.key == hidden)
            .expect("in the schema");
        let label = option_text::option_label(Some(&room.schema as &dyn OptionSet), def);
        assert!(!labels.contains(&label), "{label} is the desktop's");
    }

    // Controls: the Controllers row opens the screen; Back returns to it.
    room.press(&[PadAction::NextTab]);
    assert_eq!(room.target(), at(ShelfKey::Rows, 0));
    room.press(&[PadAction::Confirm]);
    assert_eq!(room.screen(), Screen::Controllers(System::MegaDrive));
    room.pass(&[]);
    room.press(&[PadAction::Back]);
    assert_eq!(room.screen(), Screen::Settings);
    assert_eq!(room.target(), at(ShelfKey::Rows, 0));
    room.press(&[PadAction::Back, PadAction::Back]);
    assert_eq!(room.screen(), Screen::Home);
}

#[test]
fn every_d4_screen_meets_the_ten_foot_rules() {
    let mut room = Room::new();
    open_controllers(&mut room);
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "controllers, cards");
    room.press(&[PadAction::Down]);
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "controllers, rows");
    room.press(&[PadAction::Confirm]);
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "controllers, assign prompt");
    room.press(&[PadAction::QuickMenu]);
    room.press(&[PadAction::Back, PadAction::Back, PadAction::Back]);
    assert_eq!(room.screen(), Screen::Home);

    room.press(&[PadAction::Search]);
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "search, keyboard");
    room.press(&[
        PadAction::Down,
        PadAction::Down,
        PadAction::Down,
        PadAction::Down,
    ]);
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "search, special keys");
    room.press(&[PadAction::Back]);

    room.shell.living_room.open_settings();
    room.pass(&[]);
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "settings, pages");
    room.press(&[PadAction::Right]);
    let (_, tree) = room.pass(&[]);
    check(&room, &tree, "settings, library rows");
}
