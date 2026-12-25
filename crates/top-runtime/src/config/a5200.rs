// SPDX-License-Identifier: MPL-2.0
//! Reads the Atari 5200 controls that older settings files stored in their own
//! way: two binding tables, and three options for each jack. They become rows
//! of the declared controls (ADR-0065 §13, step 10).
//!
//! # Rules
//!
//! 1. A row is written where the old settings say something else than the scope
//!    above: the defaults for all games, and the settings for all games for one
//!    game. A game that plugs in its own Trak-Balls also gets rows where the
//!    mouse goes to another jack than the rows for all games say. What a scope
//!    already has in the new form stays.
//! 2. The old settings go when they are read. A value or a table row that this
//!    build cannot read stays as it is and counts as absent, so a second run
//!    changes nothing.
//! 3. The recorded travel goes to the stick that steered the jack. When two
//!    jacks had the same stick, the first one counts.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use top_host_api::DevicePath;
use top_session::{A5200_KEYPAD, A5200_MASTERPLAY, A5200_STICK, A5200_TRAKBALL};

use super::Config;
use crate::input::{
    Binding, Button, HostSource, RowOverride, StickCalibration,
    a5200::{A5200_JACKS, Method, Setup, default_pad, pressers, row, stick},
    calibration_key, effective, option_key,
};

const BINDINGS: &str = "a52_bindings";
const GAME_BINDINGS: &str = "game_a52_bindings";

type Options = BTreeMap<String, String>;

/// How one scope drives the four jacks.
#[derive(Clone)]
struct Old {
    pad: Vec<Binding>,
    setups: [Setup; A5200_JACKS as usize],
    travel: [Option<StickCalibration>; A5200_JACKS as usize],
    /// The jacks that hold a Trak-Ball. The first of them has the mouse.
    balls: [bool; A5200_JACKS as usize],
}

impl Default for Old {
    fn default() -> Self {
        Self {
            pad: default_pad(),
            setups: Default::default(),
            travel: Default::default(),
            balls: Default::default(),
        }
    }
}

fn method(value: &str) -> Option<Method> {
    Some(match value {
        "analog" => Method::Analog,
        "digital" => Method::Digital,
        "mouse" => Method::Mouse,
        "right-stick" => Method::RightStick,
        _ => return None,
    })
}

/// Take an option that `read` understands. Another value stays.
fn take<T>(options: &mut Options, key: &str, read: impl Fn(&str) -> Option<T>) -> Option<T> {
    let value = read(options.get(key)?)?;
    options.remove(key);
    Some(value)
}

/// Take the rows of a table that this build can read. `None` when there is
/// none, unless the table says that everything is unbound.
fn take_rows<T: DeserializeOwned>(rows: &mut Vec<toml::Value>) -> Option<Vec<T>> {
    let empty = rows.is_empty();
    let mut read = Vec::new();
    rows.retain(|row| match row.clone().try_into() {
        Ok(row) => {
            read.push(row);
            false
        }
        Err(_) => true,
    });
    (empty || !read.is_empty()).then_some(read)
}

impl Old {
    /// Take what a scope says over this one. Returns whether it said anything.
    fn read(&mut self, options: &mut Options) -> bool {
        let mut found = false;
        for jack in 0..usize::from(A5200_JACKS) {
            let name = format!("a5200.port{}", jack + 1);
            if let Some(unit) = options.get(&name) {
                self.balls[jack] = unit == "trakball";
            }
            if let Some(method) = take(options, &format!("{name}.input"), method) {
                self.setups[jack].method = method;
                found = true;
            }
            let dead_zone = |value: &str| value.parse().ok();
            if let Some(dead_zone) = take(options, &format!("{name}.deadzone"), dead_zone) {
                self.setups[jack].dead_zone = dead_zone;
                found = true;
            }
            let travel = StickCalibration::from_setting;
            if let Some(travel) = take(options, &format!("{name}.calibration"), travel) {
                self.travel[jack] = Some(travel);
                found = true;
            }
        }
        found
    }

    /// What presses each control and the two keypad keys, and the travel of the
    /// sticks.
    fn rows(&self) -> Options {
        let mut rows = Options::new();
        for jack in 0..A5200_JACKS {
            let at = usize::from(jack);
            let path = DevicePath::port(jack.into());
            let mouse = !self.balls[..at].contains(&true);
            for unit in [&A5200_STICK, &A5200_MASTERPLAY, &A5200_TRAKBALL] {
                for control in unit.controls {
                    let sources = row(unit, control, jack, &self.pad, self.setups[at], mouse);
                    rows.insert(option_key(path, unit.key, control.key), text(&sources));
                }
            }
            for (key, button) in [("start", Button::Start), ("pause", Button::Select)] {
                let mut controls = pressers(&self.pad, jack, button);
                controls.sort_unstable();
                let sources: Vec<_> = controls.into_iter().map(HostSource::Control).collect();
                rows.insert(option_key(path, A5200_KEYPAD.key, key), text(&sources));
            }
            if let Some(travel) = self.travel[at] {
                let (slot, side) = stick(&self.pad, jack, self.setups[at].method);
                rows.entry(calibration_key(slot, side))
                    .or_insert_with(|| travel.to_setting());
            }
        }
        rows
    }

    /// The rows that differ from what plays without them: the rows `above`, and
    /// the defaults where that has none. The defaults follow the units of this
    /// scope, but a row does not.
    fn changes(&self, above: &Options) -> Options {
        let plain = Self {
            balls: self.balls,
            ..Self::default()
        };
        let mut before = plain.rows();
        before.extend(above.clone());
        let mut rows = self.rows();
        rows.retain(|key, row| before.get(key) != Some(row));
        rows
    }
}

/// Add rows to a scope. One that it already has stays.
fn add(options: &mut Options, rows: &Options) {
    for (key, row) in rows {
        options.entry(key.clone()).or_insert_with(|| row.clone());
    }
}

fn text(sources: &[HostSource]) -> String {
    if sources.is_empty() {
        "null".into()
    } else {
        serde_json::to_string(sources).expect("serializable sources")
    }
}

pub(super) fn migrate(config: &mut Config) {
    let mut global = Old::default();
    let mut found = global.read(&mut config.options);
    if let Some(toml::Value::Array(rows)) = config.extra.get_mut(BINDINGS) {
        if let Some(pad) = take_rows(rows) {
            global.pad = pad;
            found = true;
        }
        if rows.is_empty() {
            config.extra.remove(BINDINGS);
        }
    }
    let above = if found {
        global.changes(&Options::new())
    } else {
        Options::new()
    };
    add(&mut config.options, &above);

    let mut tables: BTreeMap<String, Vec<RowOverride>> = BTreeMap::new();
    if let Some(toml::Value::Table(games)) = config.extra.get_mut(GAME_BINDINGS) {
        games.retain(|game, rows| {
            let toml::Value::Array(rows) = rows else {
                return true;
            };
            if let Some(read) = take_rows(rows) {
                tables.insert(game.to_owned(), read);
            }
            !rows.is_empty()
        });
        if games.is_empty() {
            config.extra.remove(GAME_BINDINGS);
        }
    }
    let hosted = &config.libretro.game_cores;
    let games: Vec<_> = config
        .game_options
        .keys()
        .chain(tables.keys())
        // A libretro core names its own options.
        .filter(|key| !crate::content_key::is_libretro(key) && !hosted.contains_key(*key))
        .cloned()
        .collect();
    for key in games {
        let mut game = global.clone();
        let mut options = config.game_options.remove(&key).unwrap_or_default();
        let mut found = game.read(&mut options);
        if let Some(rows) = tables.remove(&key) {
            game.pad = effective(&global.pad, &rows);
            found = true;
        }
        if found || !above.is_empty() {
            add(&mut options, &game.changes(&above));
        }
        if !options.is_empty() {
            config.game_options.insert(key, options);
        }
    }
}

#[cfg(test)]
mod tests;
