// SPDX-License-Identifier: MPL-2.0
//! The clocks of a running game (ADR-0069 §8): what each one shows, how it
//! started, and the three commands that change it.
//!
//! # Rules
//!
//! 1. Nothing here names a console. The host gives what the running machine
//!    says of its clocks.
//! 2. One press of a button is one [`Action`].
//! 3. A counter has no date, so it has no field for one.

use egui::{ComboBox, DragValue, TextEdit, Ui, Window};
use top_host_api::{
    DevicePath,
    clock::{Civil, CivilTime, ClockAct, ClockReading, ClockSource, ClockValue},
};
use top_i18n::t;

use crate::design::{self, Button, space, text};

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    /// Set the clock to the time of the computer.
    SetToNow(DevicePath),
    Change(DevicePath, ClockAct),
}

/// What the player typed for one clock.
#[derive(Clone, Debug)]
struct Entry {
    /// `None` until the clock showed a date.
    date: Option<String>,
    amount: u64,
    unit: u64,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            date: None,
            amount: 1,
            unit: HOUR,
        }
    }
}

/// "2024-02-29 12:34:56", the same in every language.
#[must_use]
pub fn date_text(date: CivilTime) -> String {
    let date = date.civil();
    format!(
        "{:04}-{:02}-{:02} {}",
        date.year,
        date.month,
        date.day,
        time_text(
            u64::from(date.hour) * HOUR + u64::from(date.minute) * MINUTE + u64::from(date.second)
        )
    )
}

/// The time of day of a number of seconds.
fn time_text(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / HOUR % 24,
        seconds / MINUTE % 60,
        seconds % 60
    )
}

/// Reads a date of the form of [`date_text`]. The seconds may be missing.
#[must_use]
pub fn parse_date(text: &str) -> Option<CivilTime> {
    let (date, time) = text.trim().split_once(' ')?;
    let mut date = date.split('-');
    let mut time = time.trim().split(':');
    let civil = Civil {
        year: date.next()?.parse().ok()?,
        month: date.next()?.parse().ok()?,
        day: date.next()?.parse().ok()?,
        weekday: 0,
        hour: time.next()?.parse().ok()?,
        minute: time.next()?.parse().ok()?,
        second: time.next().map_or(Ok(0), str::parse).ok()?,
    };
    if date.next().is_some() || time.next().is_some() {
        return None;
    }
    CivilTime::from_civil(&civil)
}

/// "3 days, 04:05:06".
fn span_text(seconds: u64) -> String {
    t!(
        "clock-span",
        days = seconds / DAY,
        time = time_text(seconds)
    )
}

/// The window over a running game. The game goes on behind it.
#[derive(Default)]
pub struct ClockWindow {
    open: bool,
    entries: Vec<Entry>,
}

impl ClockWindow {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Opens or closes it. What was typed before is gone.
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        self.entries.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context, clocks: &[ClockReading]) -> Option<Action> {
        let mut action = None;
        self.entries.resize_with(clocks.len(), Entry::default);
        let entries = &mut self.entries;
        Window::new(t!("clock-title"))
            .id(egui::Id::unique("clock"))
            .open(&mut self.open)
            .collapsible(false)
            .default_width(340.)
            .vscroll(true)
            .show(ctx, |ui| {
                design::comfortable(ui);
                for (index, (clock, entry)) in clocks.iter().zip(entries).enumerate() {
                    if index > 0 {
                        ui.add_space(space::MD);
                    }
                    ui.push_id(("clock", index), |ui| {
                        action = row(ui, clock, entry).or(action);
                    });
                }
            });
        action
    }
}

fn row(ui: &mut Ui, clock: &ClockReading, entry: &mut Entry) -> Option<Action> {
    let mut action = None;
    ui.label(text::section(match clock.value {
        ClockValue::Date(Some(date)) => date_text(date),
        ClockValue::Date(None) => t!("clock-no-date"),
        ClockValue::Counter(seconds) => span_text(seconds),
    }));
    if let Some(origin) = clock.origin {
        ui.label(text::help(t!(
            "clock-source",
            source = match origin.source {
                ClockSource::Host => "host",
                ClockSource::Fixed => "fixed",
                ClockSource::Entered => "entered",
            }
        )));
        if let Some(away) = origin.away.filter(|away| *away > 0) {
            ui.label(text::help(t!("clock-away", span = span_text(away))));
        }
    }
    let path = clock.path;
    if let ClockValue::Date(shown) = clock.value {
        let now = t!("clock-set-now");
        if ui.add(Button::secondary(&now).small()).clicked() {
            action = Some(Action::SetToNow(path));
        }
        if entry.date.is_none() {
            entry.date = shown.map(date_text);
        }
        let typed = entry.date.get_or_insert_default();
        let label = ui.label(text::label(t!("clock-set-label")));
        ui.horizontal_wrapped(|ui| {
            let field = ui
                .add(
                    TextEdit::singleline(typed)
                        .hint_text(date_text(CivilTime::Y2000))
                        .desired_width(170.),
                )
                .labelled_by(label.id);
            design::focus_ring(ui, &field);
            let date = parse_date(typed);
            let set = t!("clock-set");
            let set = ui.add_enabled(date.is_some(), Button::secondary(&set).small());
            if set.clicked()
                && let Some(date) = date
            {
                action = Some(Action::Change(path, ClockAct::Set(date)));
            }
        });
        if parse_date(typed).is_none() {
            ui.label(text::help(t!(
                "clock-set-form",
                example = date_text(CivilTime::Y2000)
            )));
        }
    }
    let label = ui.label(text::label(t!("clock-advance-label")));
    ui.horizontal_wrapped(|ui| {
        let amount = ui
            .add(DragValue::new(&mut entry.amount).range(1..=9999))
            .labelled_by(label.id);
        design::focus_ring(ui, &amount);
        let name = |unit| {
            t!(
                "clock-unit",
                unit = match unit {
                    MINUTE => "minutes",
                    HOUR => "hours",
                    _ => "days",
                }
            )
        };
        let unit = ComboBox::from_id_salt("unit")
            .selected_text(name(entry.unit))
            .show_ui(ui, |ui| {
                for unit in [MINUTE, HOUR, DAY] {
                    ui.selectable_value(&mut entry.unit, unit, name(unit));
                }
            })
            .response
            .labelled_by(label.id);
        design::focus_ring(ui, &unit);
        let advance = t!("clock-advance");
        if ui.add(Button::secondary(&advance).small()).clicked() {
            let act = ClockAct::Advance(entry.amount * entry.unit);
            action = Some(Action::Change(path, act));
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_clock_date_is_the_date_that_is_shown() {
        for text in [
            "1970-01-01 00:00:00",
            "2024-02-29 23:59:59",
            "9999-12-31 23:59:59",
        ] {
            assert_eq!(parse_date(text).map(date_text).as_deref(), Some(text));
        }
        assert_eq!(parse_date(" 2000-1-1 0:00 "), Some(CivilTime::Y2000));
    }

    #[test]
    fn a_typed_clock_date_that_does_not_exist_is_refused() {
        for text in [
            "",
            "2024-02-29",
            "2023-02-29 12:00",
            "2024-13-01 12:00",
            "2024-01-01 24:00",
            "1969-12-31 23:59",
            "2024-01-01-01 12:00",
            "2024-01-01 12:00:00:00",
            "2024-01-01 12",
            "today 12:00",
        ] {
            assert_eq!(parse_date(text), None, "{text}");
        }
    }
}
