// SPDX-License-Identifier: MPL-2.0
//! The living room's two preferences (UX-D5): off by default, absent from
//! the file while off, and read back when on.
use super::*;

#[test]
fn living_room_preferences_are_omitted_while_off() {
    let fields = toml::Table::try_from(Config::default()).unwrap();
    assert!(!fields.contains_key("start_in_living_room"), "{fields:?}");
    assert!(!fields.contains_key("living_room_sounds"), "{fields:?}");
    // A config written before the preferences existed reads them as off.
    let old: Config = toml::from_str("version = 1\nlanguage = \"pt-BR\"\n").unwrap();
    assert!(!old.start_in_living_room);
    assert!(!old.living_room_sounds);
}

#[test]
fn living_room_preferences_round_trip_when_on() {
    for (start, sounds) in [(true, false), (false, true), (true, true)] {
        let config = Config {
            start_in_living_room: start,
            living_room_sounds: sounds,
            ..Config::default()
        };
        let fields = toml::Table::try_from(&config).unwrap();
        assert_eq!(
            fields.get("start_in_living_room"),
            start.then_some(&toml::Value::Boolean(true))
        );
        assert_eq!(
            fields.get("living_room_sounds"),
            sounds.then_some(&toml::Value::Boolean(true))
        );
        let text = toml::to_string(&fields).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.start_in_living_room, start, "{text}");
        assert_eq!(back.living_room_sounds, sounds, "{text}");
    }
}
