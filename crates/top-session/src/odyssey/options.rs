// SPDX-License-Identifier: MPL-2.0
//! What is chosen before the power switch: the production run of the board and
//! how the vertical oscillator is taken (ADR-0047 §3). Keys and values are in
//! settings and movies and never change.

use alloc::{string::String, vec::Vec};

use top_core::odyssey::{BoardRun, Config, VerticalLock};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionSet, OptionValue};

use super::OdysseySession;

pub const ODYSSEY_RUN_KEY: &str = "odyssey_run";
pub const ODYSSEY_VERTICAL_KEY: &str = "odyssey_vertical";

/// The default comes first. The 50 Hz export board has no parameters (U-4249).
const RUNS: [(BoardRun, &str, &str); 3] = [
    (BoardRun::BlakRun2, "blak-2", "BLAK, second run (1973)"),
    (BoardRun::Blak1972Run1, "blak-1", "BLAK, first run (1972)"),
    (BoardRun::Bk12, "bk12", "BK12 (1974)"),
];
const VERTICAL: [(VerticalLock, &str, &str); 2] = [
    (VerticalLock::Locked, "locked", "Steady"),
    (VerticalLock::Free, "free", "Free-running"),
];

fn option<T>(key: &str, label: &str, values: &[(T, &str, &str)]) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: String::new(),
        category: None,
        values: values
            .iter()
            .map(|&(_, key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: values[0].1.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

#[must_use]
pub fn odyssey_option_schema() -> Vec<OptionDef> {
    [
        option(ODYSSEY_RUN_KEY, "Circuit board", &RUNS),
        option(ODYSSEY_VERTICAL_KEY, "Vertical hold", &VERTICAL),
    ]
    .into()
}

fn key_of<T: Copy + PartialEq>(
    values: &[(T, &'static str, &str)],
    chosen: T,
) -> Option<&'static str> {
    let row = values.iter().find(|(value, ..)| *value == chosen);
    row.map(|(_, key, _)| *key)
}

/// The value of [`ODYSSEY_RUN_KEY`] for a board run.
#[must_use]
pub fn odyssey_run_key(run: BoardRun) -> &'static str {
    key_of(&RUNS, run).unwrap_or(RUNS[0].1)
}

/// Set the option `key` of `config`. False for one that does not exist.
pub fn odyssey_select(config: &mut Config, key: &str, value: &str) -> bool {
    let known = match key {
        ODYSSEY_RUN_KEY => RUNS
            .iter()
            .find(|row| row.1 == value)
            .map(|row| config.run = row.0),
        ODYSSEY_VERTICAL_KEY => VERTICAL
            .iter()
            .find(|row| row.1 == value)
            .map(|row| config.lock = row.0),
        _ => None,
    };
    known.is_some()
}

impl OptionSet for OdysseySession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        match key {
            ODYSSEY_RUN_KEY => key_of(&RUNS, self.config().run),
            ODYSSEY_VERTICAL_KEY => key_of(&VERTICAL, self.config().lock),
            _ => None,
        }
    }
}
