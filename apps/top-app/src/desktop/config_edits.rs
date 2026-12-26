// SPDX-License-Identifier: MPL-2.0
//! Every settings edit that writes the config file, at the byte level
//! (reference 342 review). Each test opens the same file, which holds fields this
//! build does not know and values it cannot read in every table, edits
//! one entry through the desktop's own path, and saves. The file must
//! then be the fixture with that entry's text changed and nothing else.
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use top_gfx_sdl::SdlBackend;
use top_platform_sdl::SdlInput;
use top_runtime::{
    config::{Config, ConfigFile},
    input::{self, Button, Control},
};
use top_ui::{
    UiInput,
    settings::{
        ApplySetting, BindingEdit, BindingTarget, FolderEdit, SettingsChange, SettingsEdit,
    },
    shell::{Hotkey, KeyboardShortcut},
};

use super::Desktop;
use crate::{launch::tests::Scratch, library};

const FIXTURE: &str = r#"# Every table a settings edit writes, with what this build cannot read.
version = 1
content_paths = [
    '/games/a', # a literal string
    { path = "/games/future", recursive = false },
    "/games/b",
]
future_top = { kept = true }

[options]
"input.pad_layout_version" = "1"
md_region = "us" # the console's region
future_number = 3

[game_options.demo]
md_pad_1 = "3" # standard pad for this one
future_flag = true

[game_options.other]
md_region = "eu"

[game_boards]
demo = "sram"
other = { future = "board" }
third = "rom"

[hotkeys]
toggle_pause = "P"
advance_frame = 'Hyper+F8'
future_action = "F9"
screenshot = 12

[[bindings]]
control = { Key = 82 }
port = "One"
button = "Up"
note = "arrow"

[[bindings]]
control = { Mouse = 1 }
port = "One"
button = "Y"

# Enter starts, twice over.
[[bindings]]
control = { Key = 40 }
port = "One"
button = "Start"

[[bindings]]
control = { Key = 40 }
port = "One"
button = "Start"
note = "the same key, written by a future build"

[[bindings]]
control = { Key = 4 }
port = "One"
button = "Y"
calibration = { revision = 3 }

[[bindings]]
control = { Gamepad = [1, "Start"] }
port = "Two"
button = "Start"

[[game_bindings.demo]]
port = "One"
button = "Up"
controls = [{ Key = 26 }]
note = "W for up"

# Space starts it.
[[game_bindings.demo]]
port = "One"
button = "Start"
controls = [{ Key = 44 }]

[[game_bindings.demo]]
port = "One"
button = "Up"
controls = [{ Gamepad = [0, "Up"] }]
calibration = { revision = 3, deadzone = 0.25 }

[[game_bindings.demo]]
port = "Two"
button = "Future"
controls = []

[[game_bindings.other]]
port = "One"
button = "Start"
controls = [{ Key = 44 }]
"#;

/// A desktop over a copy of [`FIXTURE`], with the hotkeys loaded as the
/// desktop's `run` loads them.
fn open(name: &str) -> (Scratch, Desktop, PathBuf) {
    let (scratch, app, path) = open_text(name, FIXTURE);
    assert_eq!(
        app.config.warnings().len(),
        7,
        "{:?}",
        app.config.warnings()
    );
    let (_, unreadable) = library::load_hotkeys(&app.config.settings.hotkeys);
    assert_eq!(unreadable.len(), 1, "{unreadable:?}");
    (scratch, app, path)
}

/// A desktop over a config file holding `text`, started as `run` starts it.
fn open_text(name: &str, text: &str) -> (Scratch, Desktop, PathBuf) {
    let scratch = Scratch::new(&format!("config-edits-{name}"));
    let root = scratch.0.join("config");
    fs::create_dir_all(&root).unwrap();
    let path = root.join("config.toml");
    fs::write(&path, text).unwrap();
    let config = ConfigFile::open(path.clone()).unwrap();
    let (hotkeys, _) = library::load_hotkeys(&config.settings.hotkeys);
    let mut app = Desktop::new(
        config,
        crate::folders::Folders::legacy(root),
        SdlBackend::default(),
        Err("no audio in tests".into()),
        SdlInput::default(),
    );
    app.shell.hotkeys = hotkeys;
    (scratch, app, path)
}

/// Open the settings window for a game, or the global settings.
fn open_settings(app: &mut Desktop, game: Option<&str>) {
    let window = &mut app.settings_window;
    let input = UiInput {
        size: [400, 300],
        scale: 1.,
        time: 0.,
        focused: true,
    };
    let mut frame = app.bridge.run(input, [], |ui| {
        let opener = ui.label("Settings");
        match game {
            Some(game) => window.open_game(&opener, game.into(), game.into()),
            None => window.open_global(&opener),
        }
    });
    frame.textures.clear();
}

/// [`FIXTURE`] with each `(old, new)` replaced; each `old` occurs once.
fn edited(changes: &[(&str, &str)]) -> String {
    let mut text = FIXTURE.to_owned();
    for (old, new) in changes {
        assert_eq!(text.matches(old).count(), 1, "{old}");
        text = text.replacen(old, new, 1);
    }
    text
}

fn saved(path: &PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

fn target(port: usize, button: Button) -> BindingTarget {
    let row = library::ROWS
        .iter()
        .position(|(b, _)| *b == button)
        .unwrap();
    BindingTarget { port, row }
}

/// A global pad binding. Rebinding Start to Enter, which it already has
/// twice, writes nothing; Space replaces both Enter records, and every
/// other binding keeps its text, including one this build cannot read.
/// The new record is written as the serialiser lays it out.
#[test]
fn a_global_rebind_touches_only_its_row() {
    let (_scratch, mut app, path) = open("global");
    let inode = fs::metadata(&path).unwrap().ino();
    app.capture(target(0, Button::Start), Control::Key(40));
    assert_eq!(saved(&path), FIXTURE);
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode, "not rewritten");

    app.capture(target(0, Button::Start), Control::Key(44));
    let expected = edited(&[
        (
            "# Enter starts, twice over.\n[[bindings]]\ncontrol = { Key = 40 }\nport = \"One\"\nbutton = \"Start\"\n\n\
             [[bindings]]\ncontrol = { Key = 40 }\nport = \"One\"\nbutton = \"Start\"\nnote = \"the same key, written by a future build\"\n\n",
            "",
        ),
        (
            "[[bindings]]\ncontrol = { Gamepad = [1, \"Start\"] }\nport = \"Two\"\nbutton = \"Start\"\n",
            "[[bindings]]\ncontrol = { Gamepad = [1, \"Start\"] }\nport = \"Two\"\nbutton = \"Start\"\n\n\
             [[bindings]]\nbutton = \"Start\"\nport = \"One\"\n\n[bindings.control]\nKey = 44\n",
        ),
    ]);
    assert_eq!(saved(&path), expected);
}

/// Astra's first case (reference 342): a game stores two Up records, one with a
/// note and one with a calibration table. Rebinding Start to the key it
/// has writes nothing; rebinding it to another key changes the Start
/// record's controls and nothing else.
#[test]
fn a_game_rebind_keeps_every_record_of_other_rows() {
    let (_scratch, mut app, path) = open("game");
    let inode = fs::metadata(&path).unwrap().ino();
    open_settings(&mut app, Some("demo"));
    app.capture(target(0, Button::Start), Control::Key(44));
    assert_eq!(saved(&path), FIXTURE);
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode, "not rewritten");

    app.capture(target(0, Button::Start), Control::Key(17));
    let expected = edited(&[(
        "# Space starts it.\n[[game_bindings.demo]]\nport = \"One\"\nbutton = \"Start\"\ncontrols = [{ Key = 44 }]\n",
        "# Space starts it.\n[[game_bindings.demo]]\nport = \"One\"\nbutton = \"Start\"\ncontrols = [{ Key = 17 }]\n",
    )]);
    assert_eq!(saved(&path), expected);
}

/// A port's device, globally and for one game: one option line each.
#[test]
fn a_port_device_touches_only_its_option() {
    let (_scratch, mut app, path) = open("device");
    let change = |game: Option<&str>, key: &str, value: &str| SettingsChange {
        game: game.map(str::to_owned),
        key: key.into(),
        value: Some(value.into()),
        apply: ApplySetting::NextStart,
    };
    app.apply(change(None, "md_pad_2", "6")).unwrap();
    app.config.save().unwrap();
    let global = edited(&[(
        "future_number = 3\n",
        "future_number = 3\nmd_pad_2 = \"6\"\n",
    )]);
    assert_eq!(saved(&path), global);

    app.apply(change(Some("demo"), "md_pad_1", "6")).unwrap();
    app.config.save().unwrap();
    let expected = global.replacen(
        "md_pad_1 = \"3\" # standard pad for this one",
        "md_pad_1 = \"6\" # standard pad for this one",
        1,
    );
    assert_ne!(expected, global);
    assert_eq!(saved(&path), expected);
}

#[test]
fn mouse_and_keyboard_choices_persist_globally_and_per_game() {
    for value in [
        "sega-mouse",
        "mega-mouse",
        "saturn-keyboard",
        "xband-keyboard",
    ] {
        let game_port = if value == "xband-keyboard" {
            "md_pad_2"
        } else {
            "md_pad_1"
        };
        let (_scratch, mut app, path) = open(value);
        for (game, key) in [(None, "md_pad_2"), (Some("demo"), game_port)] {
            app.apply(SettingsChange {
                game: game.map(str::to_owned),
                key: key.into(),
                value: Some(value.into()),
                apply: ApplySetting::NextStart,
            })
            .unwrap();
        }
        open_settings(&mut app, Some("demo"));
        let controls = app.controls_page();
        assert!(controls.ports[1].rows.is_empty(), "{value}");
        assert_eq!(
            controls.ports[0].rows.is_empty(),
            value != "xband-keyboard",
            "{value}"
        );
        app.config.save().unwrap();
        let reloaded = ConfigFile::open(path.clone()).unwrap();
        assert_eq!(
            reloaded
                .settings
                .options
                .get("md_pad_2")
                .map(String::as_str),
            Some(value)
        );
        assert_eq!(
            reloaded.settings.game_options["demo"]
                .get(game_port)
                .map(String::as_str),
            Some(value)
        );
    }
}

/// Astra's second case (reference 342): `advance_frame` holds a shortcut this
/// build cannot read, and runs as its default. Setting Pause to F13, a key no
/// action has by default, changes the Pause line only. A shortcut that moves from another
/// action changes that action's line too, and nothing else.
#[test]
fn a_hotkey_edit_touches_only_the_actions_it_changes() {
    let (_scratch, mut app, path) = open("hotkeys");
    let pause = Hotkey::ALL
        .iter()
        .position(|&action| action == Hotkey::TogglePause)
        .unwrap();
    let key = |key| Some(KeyboardShortcut::new(top_ui::Modifiers::NONE, key));
    app.hotkey_edit(pause, key(top_ui::Key::F13));
    let expected = edited(&[("toggle_pause = \"P\"", "toggle_pause = \"F13\"")]);
    assert_eq!(saved(&path), expected);

    // Rewind's default, Comma, moves to Pause: Rewind now has none.
    app.hotkey_edit(pause, key(top_ui::Key::Comma));
    let expected = edited(&[
        ("toggle_pause = \"P\"", "toggle_pause = \"Comma\""),
        (
            "screenshot = 12\n",
            "screenshot = 12\nrewind_field = \"\"\n",
        ),
    ]);
    assert_eq!(saved(&path), expected);
}

#[test]
fn playback_settings_and_rewind_controller_survive_reopening_the_file() {
    let (_scratch, mut app, path) = open("playback");
    app.settings_edits(vec![
        SettingsEdit::RewindEnabled(false),
        SettingsEdit::RewindSeconds(120),
        SettingsEdit::RewindMemory(1024),
        SettingsEdit::FastForwardSpeed(Some(8)),
    ]);
    let control = Control::Gamepad(0, top_runtime::input::Button::R);
    assert!(app.capture_rewind_controller(&[control]));
    let reopened = ConfigFile::open(path).unwrap();
    assert_eq!(
        super::playback::config(&reopened.settings),
        top_runtime::PlaybackConfig {
            rewind_enabled: Some(false),
            rewind_seconds: 120,
            rewind_bytes: 1024 << 20,
            fast_forward_speed: top_runtime::FastForwardSpeed::Octuple,
        }
    );
    let stored = &reopened.settings.options[super::playback::REWIND_CONTROLLER];
    assert_eq!(serde_json::from_str::<Control>(stored).unwrap(), control);
}

/// "Use global" drops the game's Start record; "Reset port" brings back
/// port 2's defaults; "Reset this game" drops the game's readable
/// records and its port devices. Each leaves every other entry as it was,
/// including the game's unreadable record and its unknown option.
#[test]
fn use_global_and_resets_touch_only_their_entries() {
    let start = "# Space starts it.\n[[game_bindings.demo]]\nport = \"One\"\nbutton = \"Start\"\ncontrols = [{ Key = 44 }]\n\n";
    let (_scratch, mut app, path) = open("use-global");
    open_settings(&mut app, Some("demo"));
    app.binding_edit(BindingEdit::UseGlobal(target(0, Button::Start)));
    assert_eq!(saved(&path), edited(&[(start, "")]));

    let (_scratch, mut app, path) = open("reset-port");
    open_settings(&mut app, None);
    app.binding_edit(BindingEdit::Reset(1));
    let written = saved(&path);
    let two = "[[bindings]]\ncontrol = { Gamepad = [1, \"Start\"] }\nport = \"Two\"\nbutton = \"Start\"\n";
    let (before, after) = written.split_once(two).expect(&written);
    let (fixture_before, fixture_after) = FIXTURE.split_once(two).unwrap();
    assert_eq!(before, fixture_before);
    // Port 2's other eleven defaults follow its Start row.
    let (added, rest) = after.split_once("\n[[game_bindings.demo]]").unwrap();
    assert_eq!(added.matches("[[bindings]]").count(), 11, "{added}");
    assert!(!added.contains("\"One\""), "{added}");
    assert_eq!(
        format!("\n[[game_bindings.demo]]{rest}"),
        fixture_after,
        "{written}"
    );

    let (_scratch, mut app, path) = open("reset-game");
    open_settings(&mut app, Some("demo"));
    app.binding_edit(BindingEdit::ResetGame);
    let expected = edited(&[
        ("md_pad_1 = \"3\" # standard pad for this one\n", ""),
        (
            "[[game_bindings.demo]]\nport = \"One\"\nbutton = \"Up\"\ncontrols = [{ Key = 26 }]\nnote = \"W for up\"\n\n",
            "",
        ),
        (start, ""),
        (
            "[[game_bindings.demo]]\nport = \"One\"\nbutton = \"Up\"\ncontrols = [{ Gamepad = [0, \"Up\"] }]\ncalibration = { revision = 3, deadzone = 0.25 }\n\n",
            "",
        ),
    ]);
    assert_eq!(saved(&path), expected);
}

/// A library folder added and one removed: the other folders keep their
/// text, including a literal string with its comment and an entry this
/// build cannot read.
#[test]
fn a_folder_edit_touches_only_its_folder() {
    let (scratch, mut app, path) = open("folders");
    let added = scratch.0.join("new");
    fs::create_dir_all(&added).unwrap();
    let typed = added.display().to_string();
    app.folder_edit(FolderEdit::Add(typed.clone()), &[]);
    let with_new = edited(&[(
        "    \"/games/b\",\n",
        &format!("    \"/games/b\",\n    \"{typed}\",\n"),
    )]);
    assert_eq!(saved(&path), with_new);

    let drawn = app.config.settings.content_paths.clone();
    let b = drawn
        .iter()
        .position(|p| p == std::path::Path::new("/games/b"))
        .unwrap();
    app.folder_edit(FolderEdit::Remove(b), &drawn);
    let expected = with_new.replacen("    \"/games/b\",\n", "", 1);
    assert_eq!(saved(&path), expected);
}

/// A per-game setting: one line changes. A value this build could not
/// read, once set and then removed, is gone and does not come back.
#[test]
fn a_game_setting_touches_only_its_line() {
    let (_scratch, mut app, path) = open("game-setting");
    let change = |game: &str, key: &str, value: Option<&str>| SettingsChange {
        game: Some(game.into()),
        key: key.into(),
        value: value.map(str::to_owned),
        apply: ApplySetting::NextStart,
    };
    app.apply(change("other", "md_region", Some("jp"))).unwrap();
    app.config.save().unwrap();
    let region = edited(&[("md_region = \"eu\"", "md_region = \"jp\"")]);
    assert_eq!(saved(&path), region);

    app.apply(change("demo", "future_flag", Some("on")))
        .unwrap();
    app.config.save().unwrap();
    let set = region.replacen("future_flag = true", "future_flag = \"on\"", 1);
    assert_ne!(set, region);
    assert_eq!(saved(&path), set);
    app.apply(change("demo", "future_flag", None)).unwrap();
    app.config.save().unwrap();
    assert_eq!(saved(&path), region.replacen("future_flag = true\n", "", 1));
}

/// A system's global shader entry (#1223) is one quoted, dotted key in
/// `[options]`: it reads back as written, and removing it leaves the file
/// as it was.
#[test]
fn a_system_shader_entry_touches_only_its_line() {
    let (_scratch, mut app, path) = open("system-shader");
    let key = crate::shading::shader_key(top_ui::game_list::System::NeoGeoCd);
    let change = |value: Option<&str>| SettingsChange {
        game: None,
        key: key.into(),
        value: value.map(str::to_owned),
        apply: ApplySetting::Stored,
    };
    app.apply(change(Some("scanlines"))).unwrap();
    app.config.save().unwrap();
    let written = saved(&path);
    assert!(
        written.contains(r#""shader.snk.ngcd" = "scanlines""#),
        "{written}"
    );
    let reloaded = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(
        reloaded.settings.options.get(key).map(String::as_str),
        Some("scanlines")
    );
    assert!(
        !reloaded
            .settings
            .options
            .contains_key(crate::shading::SHADER_KEY)
    );
    app.apply(change(None)).unwrap();
    app.config.save().unwrap();
    assert_eq!(saved(&path), FIXTURE);
}

/// A game's cartridge board: its line changes or goes, and the others,
/// one of them a value this build cannot read, stay.
#[test]
fn a_board_choice_touches_only_its_game() {
    let (_scratch, mut app, path) = open("board");
    let board = |game: &str, choice: &str| SettingsEdit::CartridgeBoard {
        game: game.into(),
        choice: choice.into(),
    };
    app.settings_edit(board("third", "sram"), &[]);
    let third = edited(&[("third = \"rom\"", "third = \"sram\"")]);
    assert_eq!(saved(&path), third);
    app.settings_edit(board("demo", top_session::AUTO_BOARD), &[]);
    assert_eq!(saved(&path), third.replacen("demo = \"sram\"\n", "", 1));
}

// Round trips (reference 342 review, round 6). What the running session shows for
// every hotkey and pad row is exactly what a restart reads back from the
// file it saved. Each test makes one kind of edit through the desktop's
// own path and then reopens the file as `run` does.

/// Reopen the saved file as a restart does and compare it with the live
/// session: every hotkey, the global pad layer, each game's overrides and
/// the layer each game runs with, and the port devices.
fn assert_reloads_as_live(app: &Desktop, path: &Path) {
    let reopened = ConfigFile::open(path.to_owned()).unwrap();
    let (hotkeys, _) = library::load_hotkeys(&reopened.settings.hotkeys);
    for action in Hotkey::ALL {
        assert_eq!(
            hotkeys.binding(action),
            app.shell.hotkeys.binding(action),
            "{} after reload; saved: {:?}",
            action.title(),
            reopened.settings.hotkeys
        );
    }
    let (live, read) = (&app.config.settings, &reopened.settings);
    assert_eq!(read.bindings, live.bindings, "the global layer");
    let rows = |config: &Config, game: &str| {
        config
            .game_bindings
            .get(game)
            .map_or_else(Vec::new, Clone::clone)
    };
    for game in live.game_bindings.keys().chain(read.game_bindings.keys()) {
        assert_eq!(rows(read, game), rows(live, game), "{game}'s overrides");
        assert_eq!(
            input::effective(&read.bindings, &rows(read, game)),
            input::effective(&live.bindings, &rows(live, game)),
            "the layer {game} runs with"
        );
    }
    assert_eq!(read.options, live.options);
    // A game whose only option this build cannot read reads back as an
    // empty table: the same devices as none.
    let devices = |config: &Config| {
        let mut options = config.game_options.clone();
        options.retain(|_, options| !options.is_empty());
        options
    };
    assert_eq!(devices(read), devices(live));
}

/// The hotkey table the saved file holds.
fn saved_hotkeys(path: &Path) -> Vec<(String, String)> {
    let reopened = ConfigFile::open(path.to_owned()).unwrap();
    reopened.settings.hotkeys.clone().into_iter().collect()
}

fn pairs(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    entries
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

fn shortcut(key: top_ui::Key) -> KeyboardShortcut {
    KeyboardShortcut::new(top_ui::Modifiers::NONE, key)
}

fn hotkey_edit(app: &mut Desktop, action: Hotkey, shortcut: Option<KeyboardShortcut>) {
    let index = Hotkey::ALL.iter().position(|&a| a == action).unwrap();
    app.hotkey_edit(index, shortcut);
}

/// Pause stored on F2, Save slot's default, which it takes at load.
const PAUSE_ON_F2: &str = "[hotkeys]\ntoggle_pause = \"F2\"\n";

/// Astra's case (reference 342, round 5). F2 belongs to Pause and Save slot has
/// no shortcut. Moving Pause to F13 leaves F2 unbound in the session, and
/// a restart must not hand F2 back to Save slot: the F2 press that emits
/// nothing now emits nothing then (the shell runs the action
/// `Hotkeys::action` finds; see `all_default_hotkeys_emit_their_commands_
/// and_can_be_rebound` in top-ui).
#[test]
fn moving_a_hotkey_off_a_taken_default_keeps_it_unbound_after_reload() {
    let (_scratch, mut app, path) = open_text("astra-f2", PAUSE_ON_F2);
    let f2 = shortcut(top_ui::Key::F2);
    assert!(app.config.warnings().is_empty());
    assert_eq!(app.shell.hotkeys.action(f2), Some(Hotkey::TogglePause));
    assert_eq!(app.shell.hotkeys.binding(Hotkey::SaveSlot), None);

    hotkey_edit(
        &mut app,
        Hotkey::TogglePause,
        Some(shortcut(top_ui::Key::F13)),
    );
    assert_eq!(app.shell.hotkeys.action(f2), None);
    assert_reloads_as_live(&app, &path);
    let reopened = ConfigFile::open(path.clone()).unwrap();
    let (reloaded, _) = library::load_hotkeys(&reopened.settings.hotkeys);
    assert_eq!(reloaded.action(f2), None);
    assert_eq!(
        saved_hotkeys(&path),
        pairs(&[("save_slot", ""), ("toggle_pause", "F13")])
    );
}

/// Delete on a hotkey that holds another action's default.
#[test]
fn clearing_a_hotkey_round_trips() {
    let (_scratch, mut app, path) = open_text("hotkey-clear", PAUSE_ON_F2);
    hotkey_edit(&mut app, Hotkey::TogglePause, None);
    assert_eq!(app.shell.hotkeys.binding(Hotkey::TogglePause), None);
    assert_eq!(app.shell.hotkeys.binding(Hotkey::SaveSlot), None);
    assert_reloads_as_live(&app, &path);
}

/// A hotkey set back to its default shortcut drops its entry, and the
/// action whose default it had taken stays without one.
#[test]
fn a_hotkey_back_on_its_default_round_trips() {
    let (_scratch, mut app, path) = open_text("hotkey-default", PAUSE_ON_F2);
    hotkey_edit(
        &mut app,
        Hotkey::TogglePause,
        Some(shortcut(top_ui::Key::P)),
    );
    assert_eq!(app.shell.hotkeys.binding(Hotkey::SaveSlot), None);
    assert_reloads_as_live(&app, &path);
    assert_eq!(saved_hotkeys(&path), pairs(&[("save_slot", "")]));
}

/// A shortcut taken from another action, then moved on: neither action
/// gets a default back.
#[test]
fn a_taken_hotkey_round_trips() {
    let (_scratch, mut app, path) = open_text("hotkey-take", PAUSE_ON_F2);
    hotkey_edit(
        &mut app,
        Hotkey::Screenshot,
        Some(shortcut(top_ui::Key::F2)),
    );
    assert_eq!(app.shell.hotkeys.binding(Hotkey::TogglePause), None);
    assert_reloads_as_live(&app, &path);
    hotkey_edit(
        &mut app,
        Hotkey::Screenshot,
        Some(shortcut(top_ui::Key::F9)),
    );
    assert_reloads_as_live(&app, &path);
}

/// A file that gives F5 to two actions: the later one wins at load, and
/// Continue, whose default it is, has none. Moving the winner keeps both
/// others as the session has them.
#[test]
fn a_conflict_resolved_at_load_round_trips() {
    let text = "[hotkeys]\ntoggle_pause = \"F5\"\nscreenshot = \"F5\"\n";
    let (_scratch, mut app, path) = open_text("hotkey-conflict", text);
    let hotkeys = &app.shell.hotkeys;
    assert_eq!(hotkeys.binding(Hotkey::TogglePause), None);
    assert_eq!(hotkeys.binding(Hotkey::Continue), None);
    hotkey_edit(
        &mut app,
        Hotkey::Screenshot,
        Some(shortcut(top_ui::Key::F9)),
    );
    assert_reloads_as_live(&app, &path);
}

/// A shortcut this build cannot read runs as its default. When an edit
/// elsewhere would make a restart give that action a key the session
/// does not, its entry becomes what the session has; otherwise it stays
/// (see `a_hotkey_edit_touches_only_the_actions_it_changes`).
#[test]
fn an_unreadable_hotkey_is_replaced_only_to_keep_the_round_trip() {
    let text = "[hotkeys]\ntoggle_pause = \"Period\"\nadvance_frame = 'Hyper+F8'\n";
    let (_scratch, mut app, path) = open_text("hotkey-unreadable", text);
    assert_eq!(app.shell.hotkeys.binding(Hotkey::AdvanceFrame), None);
    hotkey_edit(
        &mut app,
        Hotkey::TogglePause,
        Some(shortcut(top_ui::Key::F13)),
    );
    assert_reloads_as_live(&app, &path);
    assert_eq!(
        saved_hotkeys(&path),
        pairs(&[("advance_frame", ""), ("toggle_pause", "F13")])
    );
}

/// A key that another pad row has moves to this row, globally.
#[test]
fn a_global_take_over_round_trips() {
    let (_scratch, mut app, path) = open("pad-take");
    app.capture(target(0, Button::Start), Control::Key(82));
    assert_reloads_as_live(&app, &path);
}

/// Delete on a global row, on a game's row, and on every global row.
#[test]
fn clearing_pad_rows_round_trips() {
    let (_scratch, mut app, path) = open("pad-clear");
    app.capture(target(0, Button::Up), Control::Key(0x4c));
    assert_reloads_as_live(&app, &path);
    open_settings(&mut app, Some("demo"));
    app.capture(target(0, Button::Start), Control::Key(0x4c));
    assert_reloads_as_live(&app, &path);

    // No row left: a restart reads no rows, not the defaults.
    let (_scratch, mut app, path) = open_text("pad-clear-all", "version = 1\n");
    for port in 0..library::PORTS.len() {
        for row in 0..library::ROWS.len() {
            app.capture(BindingTarget { port, row }, Control::Key(0x4c));
        }
    }
    assert!(app.config.settings.bindings.is_empty());
    assert_reloads_as_live(&app, &path);
}

/// Reset to defaults, on each port.
#[test]
fn a_port_reset_round_trips() {
    let (_scratch, mut app, path) = open("pad-reset");
    open_settings(&mut app, None);
    app.capture(target(1, Button::A), Control::Key(17));
    app.binding_edit(BindingEdit::Reset(0));
    assert_reloads_as_live(&app, &path);
    app.binding_edit(BindingEdit::Reset(1));
    assert_reloads_as_live(&app, &path);
}

/// Use global on a game's row, and on the last row it overrides.
#[test]
fn use_global_round_trips() {
    let (_scratch, mut app, path) = open("pad-use-global");
    open_settings(&mut app, Some("other"));
    app.binding_edit(BindingEdit::UseGlobal(target(0, Button::Start)));
    assert!(!app.config.settings.game_bindings.contains_key("other"));
    assert_reloads_as_live(&app, &path);
    open_settings(&mut app, Some("demo"));
    app.binding_edit(BindingEdit::UseGlobal(target(0, Button::Up)));
    assert_reloads_as_live(&app, &path);
}

/// A game's own row, new and then changed, and the global row it
/// overrides changed under it.
#[test]
fn a_game_override_round_trips() {
    let (_scratch, mut app, path) = open("pad-override");
    open_settings(&mut app, Some("other"));
    app.capture(target(1, Button::A), Control::Key(17));
    assert_reloads_as_live(&app, &path);
    app.capture(target(1, Button::A), Control::Gamepad(1, Button::B));
    assert_reloads_as_live(&app, &path);
    open_settings(&mut app, None);
    app.capture(target(1, Button::A), Control::Key(18));
    assert_reloads_as_live(&app, &path);
}

/// Reset this game to global: its overrides and port devices go.
#[test]
fn a_game_reset_round_trips() {
    let (_scratch, mut app, path) = open("pad-reset-game");
    open_settings(&mut app, Some("demo"));
    app.binding_edit(BindingEdit::ResetGame);
    assert_reloads_as_live(&app, &path);
}

/// In a game, a key the global layer gives another row: that row loses
/// it for the game only, as an override of its own.
#[test]
fn a_game_conflict_round_trips() {
    let (_scratch, mut app, path) = open("pad-conflict");
    open_settings(&mut app, Some("demo"));
    // Key 26 is demo's Up; Enter (40) is the global Start's.
    app.capture(target(0, Button::Down), Control::Key(26));
    assert_reloads_as_live(&app, &path);
    app.capture(target(0, Button::A), Control::Key(40));
    assert_reloads_as_live(&app, &path);
}

#[test]
fn master_volume_edits_are_global_persisted_and_announced() {
    let (_scratch, mut app, path) = open("master-volume");
    assert!(
        input::default_bindings()
            .iter()
            .all(|binding| !matches!(binding.control, Control::Key(0x2d | 0x2e | 0x56 | 0x57)))
    );
    let unchanged = fs::read_to_string(&path).unwrap();
    app.settings_edit(SettingsEdit::MasterVolume(195), &[]);
    assert_eq!(app.config.settings.master_volume.step(true).percent(), 200);
    app.set_master_volume(app.config.settings.master_volume.step(true).step(true));
    assert_eq!(app.config.settings.master_volume.percent(), 200);
    assert_eq!(app.notice.as_ref().unwrap().0, "Volume 200%");
    app.settings_edit(SettingsEdit::AudioMuted(true), &[]);
    let deadline = app.config_save_after.unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), unchanged);
    app.poll_config_save(
        deadline
            .checked_sub(std::time::Duration::from_millis(1))
            .unwrap(),
    );
    assert!(app.config.poll_save().unwrap()); // No save has been dispatched.
    app.poll_config_save(deadline);
    assert!(app.config_save_after.is_none());
    app.config.save().unwrap(); // Await the worker without sleeping in the test.
    let reopened = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(
        reopened.settings.master_volume,
        top_runtime::MasterVolume::new(200, true)
    );
    for _ in 0..50 {
        app.set_master_volume(app.config.settings.master_volume.step(false));
    }
    assert_eq!(app.config.settings.master_volume.percent(), 0);
    assert!(app.config_save_after.is_some());
    <Desktop as super::shutdown::Shutdown>::close(&mut app).unwrap();
    assert_eq!(
        ConfigFile::open(path).unwrap().settings.master_volume,
        top_runtime::MasterVolume::new(0, true)
    );
}

#[test]
fn editing_audio_buffer_target_changes_only_its_toml_value() {
    use top_runtime::AudioBufferTarget::{Ms30, Ms40};

    let source = edited(&[(
        "version = 1\n",
        "version = 1\n# Playback latency\naudio_buffer_target = \"40\" # milliseconds\n",
    )]);
    let (_scratch, mut app, path) = open_text("audio-buffer-target", &source);
    assert_eq!(app.audio_config.buffer_target, Ms40);
    app.settings_edit(SettingsEdit::AudioBufferTarget(99), &[]);
    assert!(app.config_save_after.is_none());
    app.settings_edit(SettingsEdit::AudioBufferTarget(30), &[]);
    assert_eq!(app.config.settings.audio_buffer_target, Ms30);
    assert_eq!(app.audio_config.buffer_target, Ms30);
    assert_eq!(saved(&path), source);
    app.poll_config_save(app.config_save_after.unwrap());
    app.config.save().unwrap();
    assert_eq!(
        saved(&path),
        source.replace(
            "audio_buffer_target = \"40\"",
            "audio_buffer_target = \"30\""
        )
    );
    assert_eq!(
        ConfigFile::open(path).unwrap().settings.audio_buffer_target,
        Ms30
    );
}

#[test]
fn svp_clock_roundtrips_all_values_as_one_game_option() {
    use top_host_api::OptionSet;
    let (_scratch, mut app, path) = open("svp-clock");
    for value in ["1", "1.5", "2", "3", "4"] {
        app.apply(SettingsChange {
            game: Some("demo".into()),
            key: top_session::SVP_CLOCK_KEY.into(),
            value: Some(value.into()),
            apply: ApplySetting::NextStart,
        })
        .unwrap();
        app.config.save().unwrap();
        let reloaded = ConfigFile::open(path.clone()).unwrap();
        assert_eq!(
            crate::settings(&reloaded.settings, "demo").value(top_session::SVP_CLOCK_KEY),
            Some(value)
        );
        assert_eq!(
            crate::settings(&reloaded.settings, "other").value(top_session::SVP_CLOCK_KEY),
            Some("1")
        );
        assert_eq!(
            reloaded.settings.options.get(top_session::SVP_CLOCK_KEY),
            None
        );
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("future_top = { kept = true }")
        );
    }
}

#[test]
fn legacy_per_port_bindings_are_the_device_editors_bindings() {
    use top_runtime::input::Profile;
    let (_scratch, mut app, path) = open_text(
        "port-profiles",
        r#"
[[bindings]]
port = "One"
button = "Y"
control = { Gamepad = [0, "X"] }
[[bindings]]
port = "Two"
button = "Y"
control = { Gamepad = [1, "Y"] }
[[game_bindings.demo]]
port = "Two"
button = "Y"
controls = [{ Key = 18 }]
[[sc_key_bindings]]
contact = 18
usage = 98
"#,
    );
    app.input_profile = Some(Profile::Md3);
    let row = target(0, Button::Y).row;
    let label = |app: &Desktop| app.device_catalog().selected.unwrap().rows[row].clone();
    for port in 0..2 {
        app.input_profile_port = port;
        let port_page = app.controls_page();
        let port_row = &port_page.ports[port].rows[row];
        assert_eq!(label(&app).controller, port_row.controller);
        assert!(port_row.controller.is_some());
    }
    app.capture_profile(row, Control::Gamepad(1, Button::R));
    assert_eq!(
        label(&app).controller,
        app.controls_page().ports[1].rows[row].controller
    );
    open_settings(&mut app, Some("demo"));
    app.cartridge_page = Some((
        "demo".into(),
        String::new(),
        top_ui::settings::CartridgePage::default(),
        Some(top_content::Family::MegaDrive),
    ));
    assert_eq!(
        label(&app).keyboard,
        app.controls_page().ports[1].rows[row].keyboard
    );
    app.config.save().unwrap();
    let config = &ConfigFile::open(path).unwrap().settings;
    assert!(
        config
            .bindings
            .iter()
            .any(|b| b.port == input::Port::One && b.control == Control::Gamepad(0, Button::X))
    );
    assert!(
        config
            .bindings
            .iter()
            .any(|b| b.port == input::Port::Two && b.control == Control::Gamepad(1, Button::R))
    );
    // The independently editable six-button profile inherited both original
    // port rows. Changing the standard pad above did not alter either one.
    let six = &super::input_profiles::bindings(config, "other").pads[&Profile::Md6];
    for (port, control) in [
        (input::Port::One, Control::Gamepad(0, Button::X)),
        (input::Port::Two, Control::Gamepad(1, Button::Y)),
    ] {
        assert!(six.contains(&input::Binding::new(control, port, Button::Y)));
    }
    let six_game = &super::input_profiles::bindings(config, "demo").pads[&Profile::Md6];
    assert!(six_game.contains(&input::Binding::new(
        Control::Key(18),
        input::Port::Two,
        Button::Y
    )));
    assert!(!six_game.contains(&input::Binding::new(
        Control::Gamepad(1, Button::Y),
        input::Port::Two,
        Button::Y
    )));
    assert!(config.sc_key_bindings.is_empty());
    assert_eq!(
        super::input_profiles::bindings(config, "demo")
            .declared
            .row(top_host_api::DevicePath::CONSOLE, "sc-keyboard", "s"),
        Some(&[top_runtime::input::HostSource::Control(Control::Key(98))][..])
    );
}

#[test]
fn six_button_port_and_catalog_share_rows_after_migration() {
    use top_runtime::input::{Port, Profile};
    let (_scratch, mut app, path) = open_text(
        "two-six-button-pads",
        r#"
[options]
md_pad_1 = "6"
md_pad_2 = "6"
[[game_bindings.demo]]
port = "Two"
button = "Y"
controls = [{ Key = 18 }]
"#,
    );
    app.input_profile = Some(Profile::Md6);
    let row = target(0, Button::Y).row;
    let new_control = Control::Gamepad(0, Button::X);
    let unchanged = app.controls_page().ports[1].rows[row].controller.clone();
    app.capture_profile(row, new_control);
    let ports = app.controls_page().ports;
    assert_eq!(
        ports[0].rows[row].controller,
        app.device_catalog().selected.unwrap().rows[row].controller
    );
    assert_eq!(ports[1].rows[row].controller, unchanged);

    open_settings(&mut app, Some("demo"));
    app.input_profile_port = 1;
    let target = target(1, Button::Y);
    app.capture(target, Control::Key(31));
    assert_eq!(
        app.controls_page().ports[1].rows[row].keyboard,
        app.profile_section(Profile::Md6, 1, Some("demo")).rows[row].keyboard
    );
    app.binding_edit(BindingEdit::UseGlobal(target));
    assert!(app.controls_page().ports[1].rows[row].overrides.is_none());
    app.config.save().unwrap();
    let saved = ConfigFile::open(path).unwrap();
    let mappings = super::input_profiles::bindings(&saved.settings, "demo");
    let six = &mappings.pads[&Profile::Md6];
    assert!(six.contains(&input::Binding::new(new_control, Port::One, Button::Y)));
    assert!(six.contains(&input::Binding::new(
        Control::Gamepad(1, Button::Y),
        Port::Two,
        Button::Y
    )));
    assert!(!six.contains(&input::Binding::new(Control::Key(18), Port::Two, Button::Y)));
    assert!(!saved.settings.bindings.contains(&input::Binding::new(
        new_control,
        Port::One,
        Button::Y
    )));
}

#[test]
fn adapter_occupancy_and_sc_reset_capture_follow_the_device() {
    use top_host_api::DevicePath;
    use top_runtime::input::HostSource;
    use top_ui::game_list::System;
    let (_scratch, mut app, _path) =
        open_text("adapter-occupancy", "[options]\nmd_pad_2 = 'ea-tap'\n");
    let ports = app.controls_page().ports;
    assert!(ports[0].title.contains("used by EA 4 Way Play"));
    assert!(ports[0].device.is_none() && ports[0].rows.is_empty());
    assert_eq!(ports[1].device.as_deref(), Some("md_pad_2"));

    let mut frame = top_ui::UiBridge::default().run(
        top_ui::UiInput {
            size: [400, 300],
            scale: 1.,
            time: 0.,
            focused: true,
        },
        [],
        |ui| {
            let opener = ui.button("Settings");
            app.settings_window
                .open_controls_for(&opener, System::Sc3000);
        },
    );
    frame.textures.clear();
    let page = app.controls_page();
    let kbd = &page.keys[0];
    let reset_idx = top_session::SC_KEYBOARD
        .keys
        .iter()
        .position(|k| k.key == "reset")
        .unwrap();
    let target = BindingTarget {
        port: kbd.port,
        row: kbd.row_offset + reset_idx,
    };
    app.capture(target, Control::Key(0x2a));
    assert_eq!(
        super::input_profiles::bindings(&app.config.settings, "")
            .declared
            .row(DevicePath::CONSOLE, "sc-keyboard", "reset"),
        Some(&[HostSource::Control(Control::Key(0x2a))][..])
    );
    // Delete clears the row; Reset restores the default (0x4c).
    app.capture(target, Control::Key(0x4c));
    assert_eq!(
        super::input_profiles::bindings(&app.config.settings, "")
            .declared
            .row(DevicePath::CONSOLE, "sc-keyboard", "reset"),
        Some(&[][..])
    );
    app.binding_edit(BindingEdit::Reset(kbd.port));
    assert_eq!(
        super::input_profiles::bindings(&app.config.settings, "")
            .declared
            .row(DevicePath::CONSOLE, "sc-keyboard", "reset"),
        None
    );
}
