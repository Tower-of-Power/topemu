// SPDX-License-Identifier: MPL-2.0
//! The `en-XA` pseudo-locale gate for the shell (UX-B1, #1039; ADR-0023 §9).
//!
//! Every scene below is drawn with the pseudo-locale on, and fails when an
//! `AccessKit` name, value or description, or a string painted through
//! `crate::i18n::paint_text`, is not pseudo text. Only data may stay as it
//! is: the fixture's game titles, system and hardware names, numbers,
//! shortcuts, paths and the guest card (its prompt is English on purpose).
//!
//! The library (`game_list`, `settings`) migrates in UX-B2 and has its own
//! gate in `i18n_pseudo.rs`: what a bare library draws under `en-XA` is
//! subtracted here, so the idle scenes judge the shell's own chrome.
//!
//! A live `en-US` to `en-XA` switch keeps the command palette and the slot
//! picker open, with the same widget ids, and re-words them in place.
use std::{collections::BTreeSet, num::NonZeroU64};

use top_host_api::Ratio;
use top_i18n::LocaleSnapshot;
use top_ui::{
    Key, Modifiers, UiBridge, UiEvent, UiInput,
    accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId, TreeUpdate},
    game_list::{GameId, GameList},
    i18n::{is_pseudo_text, record_painted},
    notice,
    shell::{
        Audience, AudioBand, AudioState, BoardReading, BoardSource, CompareModel, CompareSide,
        GameVideo, GuestCard, Notice, QuickMenuModel, RunningGame, SLOT_COUNT, SavedSlot, Shell,
        ShellModel, ShellStatus, SideStatus, SpeedBand, SpeedReading, cheats, performance,
    },
};

const SIZE: [u32; 2] = [1280, 800];
const EMPTY: [Option<SavedSlot<'_>>; SLOT_COUNT] = [None; SLOT_COUNT];
const GAME: GameId = GameId(14);
const BOARD: BoardReading<'static> = BoardReading {
    short: "SRAM",
    full: "Sega linear board with 8 KiB of battery-backed SRAM",
    source: BoardSource::Header,
    console: None,
    tape: None,
    pocket: false,
    neogeo: None,
};
const EXCEPTION_BOARD: BoardReading<'static> = BoardReading {
    source: BoardSource::Exception,
    ..BOARD
};
/// Accuracy workarounds as the registry names them: ids and titles are data.
const HACKS: &[(&str, &str)] = &[("HACK-0001", "Fixture approximation")];
const GUEST_TITLE: &str = "Guest fixture title";
const GUEST_BODY: &str = "Guest fixture body.";
const GUEST_PROMPT: &str = "Guest fixture prompt, in English on purpose.";

/// Text the shell shows as it is, never translated: the fixture's titles,
/// system and hardware names, the guest card and key names. A string passes
/// when nothing but these, numbers, punctuation and short key names is
/// left once they are taken out.
const DATA: &[&str] = &[
    GUEST_TITLE,
    GUEST_BODY,
    GUEST_PROMPT,
    "Sega linear board with 8 KiB of battery-backed SRAM",
    "Fixture approximation",
    "Fixture Game",
    "fixture.cue",
    "Port A",
    "Port B",
    "Mega Drive",
    "Mega CD",
    "Mega LD",
    "Master System",
    "Game Gear",
    "Neo Geo",
    "Atari 2600",
    "TopEmu",
    "OpenGL",
    "MegaSD",
    "SRAM",
    "VDP",
    "HACK",
    "Ctrl",
    "Shift",
    "Alt",
    "Cmd",
    "Space",
    "Esc",
    "Enter",
    "Tab",
    "Backspace",
    "Delete",
    // egui's built-in `Panel::resizable` accessibility label.
    "Resize panel",
];

fn xa() -> LocaleSnapshot {
    LocaleSnapshot::for_tag("en-XA")
}

/// Whether `text` is data only (see [`DATA`]).
fn is_data(text: &str) -> bool {
    let mut words: Vec<&str> = DATA.to_vec();
    words.sort_by_key(|word| std::cmp::Reverse(word.len()));
    let mut rest = text.to_owned();
    for word in words {
        rest = rest.replace(word, " ");
    }
    rest.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .all(|word| {
            word.chars().all(|c| c.is_ascii_digit())
                || (word.len() <= 3
                    && word
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
        })
}

struct Frame {
    tree: TreeUpdate,
    painted: Vec<String>,
}

impl Frame {
    /// The text a node shows: its label, or the label of what labels it.
    fn name(&self, node: &Node) -> Option<String> {
        node.label().map(str::to_owned).or_else(|| {
            self.tree
                .nodes
                .iter()
                .find(|(id, _)| node.labelled_by().contains(id))
                .and_then(|(_, label)| label.label().or(label.value()).map(str::to_owned))
        })
    }

    /// The first node with this name and one of `roles`.
    fn find(&self, roles: &[Role], name: &str) -> Option<NodeId> {
        self.tree
            .nodes
            .iter()
            .find(|(_, node)| {
                roles.contains(&node.role()) && self.name(node).as_deref() == Some(name)
            })
            .map(|(id, _)| *id)
    }

    /// The first node of any role with this name.
    fn named(&self, name: &str) -> Option<NodeId> {
        self.tree
            .nodes
            .iter()
            .find(|(_, node)| self.name(node).as_deref() == Some(name))
            .map(|(id, _)| *id)
    }

    fn click(&self, name: &str) -> UiEvent {
        let id = self
            .find(&[Role::Button, Role::MenuItem], name)
            .unwrap_or_else(|| panic!("no button or menu item {name:?}: {:?}", self.strings()));
        UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }

    /// Every visible string: node names, values and descriptions, and
    /// painted text.
    fn strings(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for (_, node) in &self.tree.nodes {
            if node.role() == Role::TextRun {
                // Multi-line labels emit one TextRun per wrapped line beside
                // the full Label node; checking TextRun splits pseudo tokens.
                continue;
            }
            out.extend(node.label().map(str::to_owned));
            out.extend(node.value().map(str::to_owned));
            out.extend(node.description().map(str::to_owned));
        }
        out.extend(self.painted.iter().cloned());
        out.retain(|text| text.chars().any(char::is_alphabetic));
        out
    }

    /// The strings that are neither pseudo text, data, nor in `library`.
    fn untranslated(&self, library: &BTreeSet<String>) -> Vec<String> {
        self.strings()
            .into_iter()
            .filter(|text| !is_pseudo_text(text) && !is_data(text) && !library.contains(text))
            .collect()
    }

    /// The gate: nothing in this scene is left in English.
    fn assert_translated(&self, scene: &str, library: &BTreeSet<String>) {
        let left = self.untranslated(library);
        assert!(
            left.is_empty(),
            "{scene}: {} strings are not pseudo text:\n{}",
            left.len(),
            left.join("\n")
        );
    }

    fn assert_shows(&self, id: &str) {
        let text = xa().t(id);
        assert!(
            self.strings().contains(&text),
            "{id} not shown as {text:?}: {:?}",
            self.strings()
        );
    }
}

#[derive(Default)]
struct Script {
    bridge: UiBridge,
    shell: Shell,
    tick: u32,
}

impl Script {
    fn pseudo() -> Self {
        let mut script = Self::default();
        script.bridge.set_locale(xa());
        script
    }

    fn run(
        &mut self,
        events: impl IntoIterator<Item = UiEvent>,
        mut draw: impl FnMut(&mut Shell, &mut egui::Ui),
    ) -> Frame {
        self.tick += 1;
        let input = UiInput {
            size: SIZE,
            scale: 1.,
            time: f64::from(self.tick) / 60.,
            focused: true,
        };
        let shell = &mut self.shell;
        let bridge = &mut self.bridge;
        let (mut out, painted) = record_painted(|| bridge.run(input, events, |ui| draw(shell, ui)));
        out.textures.clear();
        Frame {
            tree: out.accessibility.expect("AccessKit is on"),
            painted,
        }
    }

    /// A shell pass with `model`.
    fn frame(
        &mut self,
        model: &ShellModel<'_>,
        events: impl IntoIterator<Item = UiEvent>,
    ) -> Frame {
        let model = *model;
        self.run(events, |shell, ui| {
            let _ = shell.show(ui, model);
        })
    }

    /// Two passes, so sizes and popups settle.
    fn settled(&mut self, model: &ShellModel<'_>) -> Frame {
        self.frame(model, []);
        self.frame(model, [])
    }

    /// Open a bar menu by its pseudo title.
    fn open_menu(&mut self, model: &ShellModel<'_>, id: &str) -> Frame {
        let bar = self.settled(model);
        self.frame(model, [bar.click(&xa().t(id))]);
        self.frame(model, [])
    }

    /// Game → State slots…, in the current locale.
    fn open_picker(&mut self, model: &ShellModel<'_>, locale: &LocaleSnapshot) -> Frame {
        let bar = self.settled(model);
        self.frame(model, [bar.click(&locale.t("shell-menu-game"))]);
        let menu = self.frame(model, []);
        self.frame(model, [menu.click(&locale.t("shell-menu-state-slots"))]);
        self.frame(model, [])
    }
}

/// What a bare library draws under `en-XA`: UX-B2's surface, not judged
/// here.
fn library_strings() -> BTreeSet<String> {
    let mut script = Script::pseudo();
    let mut list = GameList::default();
    script.run([], |_, ui| {
        let _ = list.show(ui);
    });
    script
        .run([], |_, ui| {
            let _ = list.show(ui);
        })
        .strings()
}

fn idle(audience: Audience) -> ShellModel<'static> {
    ShellModel {
        audience,
        ..ShellModel::default()
    }
}

/// A running game with the full status bar.
fn running<'a>(slots: &'a [Option<SavedSlot<'a>>; SLOT_COUNT]) -> ShellModel<'a> {
    ShellModel {
        game: Some(RunningGame {
            id: GAME,
            paused: false,
            slot_ready: true,
            debug_stop: false,
            video: Some(GameVideo {
                aspect: Ratio {
                    numerator: 4,
                    denominator: NonZeroU64::new(3).unwrap(),
                },
                native_height: 224,
            }),
            slots,
        }),
        status: ShellStatus {
            speed: Some(SpeedReading {
                ratio: 0.94,
                band: SpeedBand::Slow,
            }),
            video_backend: Some("OpenGL"),
            audio: Some(AudioState {
                band: AudioBand::PitchChanging,
                muted: false,
            }),
            board: Some(&BOARD),
            rewind_fields: 120,
            rewind_seconds: Some(2.),
            fast_forward: Some(Some(4)),
            debugger_armed: true,
            save_failures: 2,
            fired_hacks: HACKS,
            recording_seconds: Some(12.),
            ..ShellStatus::default()
        },
        debug_modified: true,
        audience: Audience::Developer,
        ..ShellModel::default()
    }
}

/// The Player view, paused, with the chips that name an exception: a board
/// read from the exception list and an accuracy workaround.
fn player_paused<'a>(slots: &'a [Option<SavedSlot<'a>>; SLOT_COUNT]) -> ShellModel<'a> {
    let mut model = running(slots);
    model.audience = Audience::Player;
    model.debug_modified = false;
    model.status.debugger_armed = false;
    model.status.board = Some(&EXCEPTION_BOARD);
    if let Some(game) = model.game.as_mut() {
        game.paused = true;
    }
    model
}

#[test]
fn idle_shell_is_translated() {
    let library = library_strings();
    for audience in Audience::ALL {
        let mut script = Script::pseudo();
        let frame = script.settled(&idle(audience));
        frame.assert_shows("shell-menu-game");
        frame.assert_translated(&format!("idle {audience:?}"), &library);
    }
}

#[test]
fn running_shell_status_bar_is_translated() {
    let library = library_strings();
    let mut script = Script::pseudo();
    let frame = script.settled(&running(&EMPTY));
    frame.assert_shows("shell-chip-debug-modified");
    frame.assert_translated("running, Developer", &library);

    let mut script = Script::pseudo();
    let frame = script.settled(&player_paused(&EMPTY));
    frame.assert_shows("shell-chip-paused");
    frame.assert_translated("paused, Player", &library);
}

#[test]
fn every_menu_is_translated() {
    let library = library_strings();
    let model = running(&EMPTY);
    for id in [
        "shell-menu-game",
        "shell-menu-view",
        "shell-menu-tools",
        "shell-menu-debug",
        "shell-menu-help",
    ] {
        let mut script = Script::pseudo();
        let frame = script.open_menu(&model, id);
        frame.assert_translated(id, &library);
    }
}

#[test]
fn quick_menu_is_translated() {
    let library = library_strings();
    let mut model = player_paused(&EMPTY);
    model.quick_menu = Some(QuickMenuModel {
        ready: true,
        save_queued: false,
    });
    let mut script = Script::pseudo();
    script
        .settled(&model)
        .assert_translated("quick menu", &library);
}

#[test]
fn command_palette_is_translated() {
    let library = library_strings();
    let model = running(&EMPTY);
    let mut script = Script::pseudo();
    script.settled(&model);
    script.frame(&model, [palette_key()]);
    let frame = script.frame(&model, []);
    assert!(script.shell.palette_open());
    frame.assert_shows("shell-palette-search");
    frame.assert_translated("command palette", &library);
}

#[test]
fn slot_picker_is_translated() {
    let library = library_strings();
    let model = running(&EMPTY);
    let mut script = Script::pseudo();
    let frame = script.open_picker(&model, &xa());
    frame.assert_shows("shell-slots-close");
    frame.assert_translated("slot picker", &library);
}

#[test]
fn side_panels_are_translated() {
    let library = library_strings();
    let model = running(&EMPTY);
    let mut script = Script::pseudo();
    script.shell.library.view.performance = true;
    script.shell.library.view.cheats = true;
    let data = performance::PanelData {
        frame_ms: vec![16.6, 16.7, 16.8],
        budget_ms: 16.7,
        measured_ms: 16.7,
        speed: 1.,
        fields: 60,
        can_record: true,
        ..performance::PanelData::default()
    };
    let mut panel = cheats::Panel::default();
    let mut pass = |script: &mut Script| {
        script.run([], |shell, ui| {
            let mut perf = |ui: &mut egui::Ui| {
                let _ = data.show(ui);
            };
            let mut cheat = |ui: &mut egui::Ui| {
                let _ = panel.show(ui);
            };
            let _ =
                shell.show_with_panels(ui, model, None, Some(&mut perf), Some(&mut cheat), None);
        })
    };
    pass(&mut script);
    let frame = pass(&mut script);
    frame.assert_shows("shell-performance-title");
    frame.assert_shows("shell-cheats-title");
    frame.assert_translated("performance and cheats panels", &library);
}

#[test]
fn compare_view_is_translated() {
    let library = library_strings();
    let side = |title: &str| CompareSide {
        title: title.into(),
        system: "Mega Drive".into(),
        can_rewind: true,
        slot_ready: true,
        video: Some(GameVideo {
            aspect: Ratio {
                numerator: 4,
                denominator: NonZeroU64::new(3).unwrap(),
            },
            native_height: 224,
        }),
        ..CompareSide::default()
    };
    let mut script = Script::pseudo();
    script.shell.set_compare(Some(CompareModel {
        sides: [side("Port A"), side("Port B")],
        ..CompareModel::default()
    }));
    let frame = script.settled(&running(&EMPTY));
    frame.assert_translated("compare view", &library);

    // Locked time has a column of its own, the sound slider and the clocks.
    let mut waiting = side("Port B");
    waiting.waiting = true;
    waiting.clock = Some(std::time::Duration::from_millis(61_005));
    script.shell.set_compare(Some(CompareModel {
        sides: [side("Port A"), waiting],
        locked: Some(top_ui::shell::LockedTime {
            balance: 40,
            same_clock: Some(false),
            ..top_ui::shell::LockedTime::default()
        }),
        ..CompareModel::default()
    }));
    let frame = script.settled(&running(&EMPTY));
    frame.assert_shows("shell-compare-waiting");
    frame.assert_shows("shell-compare-balance-split");

    // A status bar each. The second machine waits and is not heard.
    let mut model = running(&EMPTY);
    let quiet = SideStatus {
        status: ShellStatus {
            waiting: true,
            audio: Some(AudioState {
                band: AudioBand::OtherScreen,
                muted: true,
            }),
            ..ShellStatus::default()
        },
        ..SideStatus::default()
    };
    let sides = [SideStatus::default(), quiet];
    model.sides = Some(&sides);
    let frame = script.settled(&model);
    frame.assert_shows("shell-chip-audio-muted");
    frame.assert_translated("status bars of two machines", &library);
    frame.assert_translated("compare view with locked time", &library);
}

#[test]
fn notice_and_guest_card_are_translated() {
    let library = library_strings();
    let saved = xa().t("living-room-quick-slot-saved");
    let mut model = running(&EMPTY);
    model.notice = Some(Notice {
        message: &saved,
        reveal_screenshot: true,
        copy_path: Some("/Movies/Game.topmovie"),
        until: 1e9,
    });
    let mut script = Script::pseudo();
    script.settled(&model);
    script.shell.show_guest_diagnostic(
        GAME,
        GuestCard {
            title: GUEST_TITLE.into(),
            body: GUEST_BODY.into(),
            prompt: GUEST_PROMPT.into(),
        },
    );
    let frame = script.settled(&model);
    frame.assert_shows("shell-notice-show-in-folder");
    frame.assert_shows("shell-notice-copy-path");
    frame.assert_shows("shell-guest-copy-prompt");
    frame.assert_translated("notice and guest card", &library);
}

#[test]
fn modal_dialogs_are_translated() {
    let library = library_strings();
    let model = running(&EMPTY);
    let mut script = Script::pseudo();
    let pass = |script: &mut Script| {
        script.run([], |shell, ui| {
            let _ = shell.show(ui, model);
            let _ = notice::link_game_gears(ui, "Fixture Game");
            let _ = notice::mdplus_pairing(ui, "Fixture Game", "fixture.cue");
        })
    };
    pass(&mut script);
    let frame = pass(&mut script);
    frame.assert_shows("dialog-link-game-gears-title");
    frame.assert_shows("dialog-mdplus-yes");
    frame.assert_translated("modal dialogs", &library);
}

/// A language switch with the palette open keeps it open and its widgets'
/// ids, and re-words it on the next pass.
#[test]
fn live_switch_rewords_the_open_palette() {
    let model = running(&EMPTY);
    let source = LocaleSnapshot::source();
    let mut script = Script::default();
    script.settled(&model);
    script.frame(&model, [palette_key()]);
    let before = script.frame(&model, []);
    let search = before
        .named(&source.t("shell-palette-search"))
        .expect("the palette's search field");

    script.bridge.set_locale(xa());
    script.frame(&model, []);
    let after = script.frame(&model, []);
    assert!(
        script.shell.palette_open(),
        "the palette closed on a switch"
    );
    assert_eq!(
        after.named(&xa().t("shell-palette-search")),
        Some(search),
        "the search field moved with its label"
    );
    assert!(after.named(&source.t("shell-palette-search")).is_none());
}

/// The same with the slot picker open.
#[test]
fn live_switch_rewords_the_open_slot_picker() {
    let model = running(&EMPTY);
    let source = LocaleSnapshot::source();
    let mut script = Script::default();
    let before = script.open_picker(&model, &source);
    let close = before
        .find(&[Role::Button], &source.t("shell-slots-close"))
        .expect("the picker's Close button");

    script.bridge.set_locale(xa());
    script.frame(&model, []);
    let after = script.frame(&model, []);
    assert_eq!(
        after.find(&[Role::Button], &xa().t("shell-slots-close")),
        Some(close),
        "Close moved with its label, or the picker closed"
    );
    assert!(
        after
            .find(&[Role::Button], &source.t("shell-slots-close"))
            .is_none()
    );
}

/// Ctrl+K, or ⌘K on macOS, as the platform reports it.
fn palette_key() -> UiEvent {
    UiEvent::Key {
        key: Key::K,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }
}

#[test]
fn data_filter_keeps_english_out() {
    assert!(is_data("Mega Drive"));
    assert!(is_data("Ctrl+Shift+K"));
    assert!(is_data("F12"));
    assert!(is_data("94 %"));
    assert!(!is_data("Pause"));
    assert!(!is_data("Left difficulty"));
    assert!(!is_data("Board SRAM · Header"));
}
