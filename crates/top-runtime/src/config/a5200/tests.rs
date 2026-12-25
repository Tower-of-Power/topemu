// SPDX-License-Identifier: MPL-2.0
use super::super::ConfigFile;
use super::*;
use crate::input::{AxisBinding, AxisSource, Control, DeclaredBindings};
use top_host_api::controls::{Axis, Side};

const TRAVEL: &str = "10,-20,-30000,-31000,29000,32000";

fn config(text: &str) -> Config {
    let mut config: Config = toml::from_str(text).unwrap();
    migrate(&mut config);
    let once = config.clone();
    migrate(&mut config);
    assert_eq!(config, once, "a second run changes nothing");
    config
}

fn keys(options: &Options) -> Vec<&str> {
    options.keys().map(String::as_str).collect()
}

/// What a row does, whatever its text.
fn sources(options: &Options, key: &str) -> Vec<HostSource> {
    let value = &options[key];
    assert!(DeclaredBindings::default().read(key, value), "{key}");
    serde_json::from_str::<Option<Vec<HostSource>>>(value)
        .unwrap()
        .unwrap_or_default()
}

/// The default rows of the pages are the ones this reader starts from, so a
/// row that equals them is not written.
#[test]
fn the_rows_that_nothing_changed_are_the_defaults_of_the_family() {
    let rows = Old::default().rows(&[false; 4]);
    let (_, family) = crate::family::FAMILIES
        .iter()
        .find(|(family, _)| *family == top_content::Family::Atari5200)
        .unwrap();
    for port in family.ports() {
        for device in port.devices {
            let Some(controls) = device.controls else {
                continue;
            };
            let plugged = [(port.path, device)];
            let defaults = crate::input::edit::default_sources(&plugged, port.path);
            for (control, row) in controls.controls.iter().zip(defaults) {
                let key = option_key(port.path, controls.key, control.key);
                assert_eq!(rows[&key], text(&row), "{key}");
            }
        }
    }
}

#[test]
fn a_file_without_older_values_stays_as_it_is() {
    for text in [
        "",
        "[options]\n\"a5200.port1\" = \"wico\"\n\"input.a5200-stick.0.stick-x\" = \"null\"\n",
        "[game_options.demo]\n\"a5200.port2\" = \"trakball\"\n",
    ] {
        let before: Config = toml::from_str(text).unwrap();
        assert_eq!(config(text), before, "{text}");
    }
    // What the older build wrote for its defaults goes without a trace.
    let plain = config(
        "[options]\n\"a5200.port1.input\" = \"analog\"\n\"a5200.port1.deadzone\" = \"15\"\n",
    );
    assert_eq!(plain, Config::default());
}

#[test]
fn a_half_written_older_set_gives_a_valid_new_one() {
    let config = config("[options]\n\"a5200.port2.deadzone\" = \"30\"\n");
    let mut wanted = Vec::new();
    for (unit, controls) in [
        ("masterplay", &["down", "left", "right", "up"][..]),
        ("stick", &["stick-x", "stick-y"]),
        ("trakball", &["ball-x", "ball-y"]),
    ] {
        for control in controls {
            wanted.push(format!("input.a5200-{unit}.1.{control}"));
        }
    }
    assert_eq!(keys(&config.options), wanted);
    for key in &wanted {
        let row = sources(&config.options, key);
        // The ball has a line of the mouse too, which has no dead zone to move.
        let zones: Vec<_> = row
            .iter()
            .filter_map(|source| match source {
                HostSource::Axis(line) if matches!(line.source, AxisSource::Stick { .. }) => {
                    Some(line.dead_zone)
                }
                _ => None,
            })
            .collect();
        assert!(!zones.is_empty(), "{key}: {row:?}");
        assert!(zones.iter().all(|zone| *zone == 30), "{key}: {row:?}");
    }
}

#[test]
fn each_way_to_steer_becomes_its_row() {
    let config = config(&format!(
        r#"
[options]
"a5200.port1.input" = "mouse"
"a5200.port2.input" = "right-stick"
"a5200.port2.calibration" = "{TRAVEL}"
"a5200.port3.input" = "digital"
"a5200.port4.calibration" = "{TRAVEL}"
"#
    ));
    let last = |key: &str| sources(&config.options, key).pop().unwrap();
    let across = |jack: u8| format!("input.a5200-stick.{jack}.stick-x");
    assert_eq!(
        last(&across(0)),
        HostSource::Axis(AxisBinding {
            counts: true,
            sensitivity: 200,
            ..AxisSource::Mouse(Axis::X).into()
        })
    );
    assert_eq!(
        last("input.a5200-stick.0.upper-fire"),
        HostSource::Axis(AxisSource::MouseButton(1).into())
    );
    let stick = |slot, stick| AxisSource::Stick {
        slot,
        stick,
        axis: Axis::X,
    };
    assert_eq!(
        last(&across(1)),
        HostSource::Axis(stick(0, Side::Right).into())
    );
    assert_eq!(
        last(&across(2)),
        HostSource::Axis(AxisBinding {
            digital: true,
            ..stick(2, Side::Left).into()
        })
    );
    assert!(!config.options.contains_key(&across(3)));
    // The travel goes to the stick that steered the jack.
    for key in ["stick.0.right.calibration", "stick.3.left.calibration"] {
        assert_eq!(config.options[key], TRAVEL);
    }
    assert!(!config.options.keys().any(|key| key.starts_with("a5200.")));
}

#[test]
fn both_scopes_move_and_a_game_keeps_what_it_changed() {
    let config = config(
        r#"
a52_bindings = [
    { control = { Gamepad = [2, "B"] }, port = "One", button = "B" },
    { control = { Key = 7 }, port = "One", button = "Start" },
]
[options]
"a5200.port1.input" = "digital"
[game_options.demo]
"a5200.port1.input" = "analog"
other = "kept"
[game_a52_bindings]
demo = [{ port = "One", button = "B", controls = [{ Key = 9 }] }]
plain = [{ port = "Two", button = "A", controls = [] }]
"#,
    );
    assert!(config.extra.is_empty(), "{:?}", config.extra);
    let key = |usage| HostSource::Control(Control::Key(usage));
    let pad = |button| HostSource::Control(Control::Gamepad(2, button));
    let fire = "input.a5200-stick.0.lower-fire";
    assert_eq!(sources(&config.options, fire), [pad(Button::B)]);
    // The first controller of a port's rows steers it.
    let across = "input.a5200-stick.0.stick-x";
    let row = sources(&config.options, across);
    assert_eq!(crate::input::edit::stick(&row).unwrap().0, 2);
    assert_eq!(
        sources(&config.options, "input.a5200-keypad.0.start"),
        [key(7)]
    );
    assert_eq!(config.options["input.a5200-keypad.0.pause"], "null");
    assert_eq!(config.options["input.a5200-stick.1.lower-fire"], "null");

    let demo = &config.game_options["demo"];
    assert_eq!(demo["other"], "kept");
    assert_eq!(sources(demo, fire), [key(9)]);
    let HostSource::Axis(stick) = sources(demo, across)[0] else {
        panic!("a stick");
    };
    // No row of the game names a controller now, so the jack's own steers.
    assert!(!stick.digital);
    assert!(!demo.contains_key("input.a5200-keypad.0.start"));
    // Jack 2 had no button A for any game, so the game says nothing new.
    assert!(!config.game_options.contains_key("plain"));
}

/// The rows for all games say who has the mouse. A game with other units gives
/// it to its own first Trak-Ball.
#[test]
fn the_mouse_goes_to_the_first_ball_of_each_scope() {
    let has_mouse = |options: &Options, jack: u8| {
        let row = sources(options, &format!("input.a5200-trakball.{jack}.ball-x"));
        row.iter().any(|source| {
            matches!(source, HostSource::Axis(line) if matches!(line.source, AxisSource::Mouse(_)))
        })
    };
    let config = config(
        r#"
[options]
"a5200.port1" = "trakball"
"a5200.port2" = "trakball"
"a5200.port2.deadzone" = "30"
[game_options.stick]
"a5200.port1" = "cx52"
[game_options.same]
"a5200.port3" = "trakball"
"#,
    );
    assert!(!has_mouse(&config.options, 1));
    let stick = &config.game_options["stick"];
    assert!(has_mouse(stick, 1));
    assert!(
        stick
            .keys()
            .all(|key| { key == "a5200.port1" || key.starts_with("input.a5200-trakball.1.") })
    );
    // The first jack has the mouse here too, so nothing is written.
    assert_eq!(keys(&config.game_options["same"]), ["a5200.port3"]);
}

#[test]
fn a_new_row_and_what_nobody_knows_stay() {
    let config = config(
        r#"
a52_bindings = [
    { control = { Pedal = 1 }, port = "One", button = "B" },
    { control = { Key = 9 }, port = "One", button = "B" },
]
[options]
"a5200.port1.input" = "from-a-newer-version"
"a5200.port1.deadzone" = "40"
"a5200.port3.calibration" = "junk"
"input.a5200-stick.0.stick-x" = "null"
[game_a52_bindings]
demo = [{ port = "Nine", button = "B", controls = [] }]
"#,
    );
    let row: toml::Table = toml::from_str(
        "row = [{ control = { Pedal = 1 }, port = \"One\", button = \"B\" }]\n\
         game = [{ port = \"Nine\", button = \"B\", controls = [] }]",
    )
    .unwrap();
    assert_eq!(config.extra[BINDINGS], row["row"]);
    assert_eq!(config.extra[GAME_BINDINGS]["demo"], row["game"]);
    assert_eq!(config.options["a5200.port1.input"], "from-a-newer-version");
    assert_eq!(config.options["a5200.port3.calibration"], "junk");
    assert!(!config.options.contains_key("a5200.port1.deadzone"));
    assert_eq!(config.options["input.a5200-stick.0.stick-x"], "null");
    assert!(config.options.contains_key("input.a5200-stick.0.stick-y"));
    assert!(config.game_options.is_empty());
}

#[test]
fn a_hosted_game_keeps_its_own_options() {
    let text = r#"
[libretro.game_cores]
pinned = "core"
[game_options.pinned]
"a5200.port1.input" = "mouse"
"#;
    let before: Config = toml::from_str(text).unwrap();
    assert_eq!(config(text), before);
}

/// The first save after the move writes it, also when the file had only the
/// older tables, and leaves the rest of the file byte for byte.
#[test]
fn the_file_gets_the_new_rows_where_the_old_ones_were() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    let rest = "# my notes\n[later] # by a newer version\nvalue = 3   # odd   spacing\n";
    let old = "a52_bindings = [{ control = { Key = 9 }, port = \"One\", button = \"B\" }]\n";
    std::fs::write(&path, format!("{old}{rest}")).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    let moved = file.settings.clone();
    file.save_preserving_defaults().unwrap();
    drop(file);
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(!written.contains(BINDINGS), "{written}");
    assert!(written.contains(rest), "{written}");
    let mut again = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(again.settings.options, moved.options);
    again.save_preserving_defaults().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), written);
}

#[test]
fn a_file_that_cannot_be_parsed_is_not_touched() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    let broken = "[options]\n\"a5200.port1.input\" = \"mouse\"\nbroken = \n";
    std::fs::write(&path, broken).unwrap();
    assert!(ConfigFile::open(path.clone()).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
}
