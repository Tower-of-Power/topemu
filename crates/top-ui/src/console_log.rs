// SPDX-License-Identifier: MPL-2.0
//! The console window's contents: the lines the program wrote, as a terminal
//! shows them, with a bar to pause, filter, search, copy and save them.
//!
//! The labels are translated. The lines are not: they are written in English
//! wherever they come from, so that a report reads the same everywhere.
use std::collections::VecDeque;

use egui::{Color32, FontId, Label, ScrollArea, TextEdit, TextFormat, Ui, text::LayoutJob};
use top_activity::{Area, Level};
use top_i18n::t;

use crate::design::{Button, DARK, bar, focus_ring, text};

/// Rows kept. The oldest go first.
const KEPT: usize = 20_000;

/// One thing the program wrote.
#[derive(Clone, Debug)]
pub struct Line {
    /// Milliseconds since the program started.
    pub ms: u64,
    pub level: Level,
    pub area: Area,
    pub text: String,
}

/// Why the program stopped writing while this window stays open.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Ending {
    /// It said why.
    Failed(String),
    /// It said nothing: it crashed or was killed.
    Lost,
}

/// One row: a line, or one of the rows of a line with several.
struct Row {
    ms: u64,
    level: Level,
    area: Area,
    text: String,
    /// Not the first of its line: it repeats no time, level or area.
    more: bool,
}

impl Row {
    /// What stands before the text. Its width never changes.
    fn prefix(&self) -> [String; 3] {
        if self.more {
            return [" ".repeat(11), " ".repeat(6), " ".repeat(10)];
        }
        [
            format!("{:>6}.{:03} ", self.ms / 1000, self.ms % 1000),
            format!("{:<5} ", self.level.name().to_ascii_uppercase()),
            format!("{:<9} ", self.area.name()),
        ]
    }

    fn write(&self, out: &mut String) {
        for part in self.prefix() {
            out.push_str(&part);
        }
        out.push_str(&self.text);
        out.push('\n');
    }
}

/// What is shown of the rows.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Filter {
    least: Level,
    area: Option<Area>,
    /// In ASCII lower case. Empty finds everything.
    search: String,
}

impl Filter {
    fn shows(&self, row: &Row) -> bool {
        row.level >= self.least
            && self.area.is_none_or(|area| area == row.area)
            && (self.search.is_empty() || row.text.to_ascii_lowercase().contains(&self.search))
    }
}

/// What came during a pause. The rows on the screen stay as they are.
#[derive(Default)]
struct Later {
    rows: VecDeque<Row>,
    /// How many came, also those no longer in `rows`.
    count: u64,
}

/// The rows, and what the reader of the window chose to see of them.
pub struct ConsoleLog {
    rows: VecDeque<Row>,
    /// The number of the first row kept. Rows are numbered from the start.
    first: u64,
    filter: Filter,
    /// The numbers of the rows the filter shows, ascending.
    shown: VecDeque<u64>,
    search: String,
    paused: Option<Later>,
    /// The time of the last line.
    ms: u64,
    /// Lines the program left out.
    dropped: u64,
    ending: Option<Ending>,
    saved: Option<Result<String, String>>,
}

impl Default for ConsoleLog {
    fn default() -> Self {
        Self {
            rows: VecDeque::new(),
            first: 0,
            filter: Filter {
                least: Level::Debug,
                area: None,
                search: String::new(),
            },
            shown: VecDeque::new(),
            search: String::new(),
            paused: None,
            ms: 0,
            dropped: 0,
            ending: None,
            saved: None,
        }
    }
}

impl ConsoleLog {
    pub fn push(&mut self, line: &Line) {
        self.ms = line.ms;
        let mut parts = line.text.lines();
        let first = parts.next().unwrap_or_default().to_owned();
        let rest: Vec<_> = parts.map(str::to_owned).collect();
        self.push_row(line, first, false);
        for text in rest {
            self.push_row(line, text, true);
        }
    }

    fn push_row(&mut self, line: &Line, text: String, more: bool) {
        let row = Row {
            ms: line.ms,
            level: line.level,
            area: line.area,
            text,
            more,
        };
        if let Some(later) = &mut self.paused {
            if later.rows.len() == KEPT {
                later.rows.pop_front();
            }
            later.rows.push_back(row);
            later.count += 1;
        } else {
            self.add(row);
        }
    }

    fn add(&mut self, row: Row) {
        if self.rows.len() == KEPT {
            self.rows.pop_front();
            self.first += 1;
            if self.shown.front().is_some_and(|&row| row < self.first) {
                self.shown.pop_front();
            }
        }
        if self.filter.shows(&row) {
            self.shown.push_back(self.first + self.rows.len() as u64);
        }
        self.rows.push_back(row);
    }

    fn pause(&mut self) {
        self.paused.get_or_insert_default();
    }

    /// Go on with what came during the pause.
    fn resume(&mut self) {
        for row in self.paused.take().unwrap_or_default().rows {
            self.add(row);
        }
    }

    /// `count` lines are missing here.
    pub fn dropped(&mut self, count: u64) {
        self.dropped = self.dropped.saturating_add(count);
        self.push(&Line {
            ms: self.ms,
            level: Level::Warn,
            area: Area::App,
            text: format!("{count} lines left out here: they came faster than this window reads"),
        });
    }

    /// The program ended. The first reason stays.
    pub fn end(&mut self, ending: Ending) {
        if self.ending.is_some() {
            return;
        }
        self.push(&Line {
            ms: self.ms,
            level: Level::Error,
            area: Area::App,
            text: match &ending {
                Ending::Failed(error) => format!("TopEmu ended with an error: {error}"),
                Ending::Lost => {
                    "TopEmu ended without closing: it crashed or was stopped from outside".into()
                }
            },
        });
        self.ending = Some(ending);
    }

    #[must_use]
    pub const fn ending(&self) -> Option<&Ending> {
        self.ending.as_ref()
    }

    /// What came of saving: the file, or why there is none.
    pub fn saved(&mut self, saved: Result<String, String>) {
        self.saved = Some(saved);
    }

    fn set_filter(&mut self, filter: Filter) {
        if filter == self.filter {
            return;
        }
        self.filter = filter;
        self.shown = (self.first..)
            .zip(&self.rows)
            .filter(|(_, row)| self.filter.shows(row))
            .map(|(number, _)| number)
            .collect();
    }

    fn row(&self, number: u64) -> Option<&Row> {
        self.rows
            .get(usize::try_from(number.checked_sub(self.first)?).ok()?)
    }

    /// The rows on the screen and above it, as text.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        for row in self.shown.iter().filter_map(|&number| self.row(number)) {
            row.write(&mut text);
        }
        text
    }

    fn clear(&mut self) {
        self.rows.clear();
        self.shown.clear();
        if let Some(later) = &mut self.paused {
            *later = Later::default();
        }
        self.dropped = 0;
    }

    /// Draw the whole window. Returns the text to save, if that was asked.
    pub fn show(&mut self, ui: &mut Ui) -> Option<String> {
        let mut save = None;
        egui::Panel::top("console bar")
            .frame(bar(ui))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| save = self.show_bar(ui));
                self.show_notes(ui);
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(DARK.sunken)
                    .inner_margin(egui::Margin::same(6)),
            )
            .show(ui, |ui| self.show_rows(ui));
        save
    }

    fn show_bar(&mut self, ui: &mut Ui) -> Option<String> {
        let label = if self.paused.is_some() {
            t!("console-resume")
        } else {
            t!("console-pause")
        };
        if ui.add(Button::secondary(&label).small()).clicked() {
            if self.paused.is_some() {
                self.resume();
            } else {
                self.pause();
            }
        }

        let mut filter = self.filter.clone();
        let label = ui.label(text::label(t!("console-level")));
        let picker = egui::ComboBox::from_id_salt("console level")
            .selected_text(level_label(filter.least))
            .show_ui(ui, |ui| {
                for level in Level::ALL {
                    ui.selectable_value(&mut filter.least, level, level_label(level));
                }
            });
        focus_ring(ui, &picker.response.labelled_by(label.id));

        let label = ui.label(text::label(t!("console-area")));
        let picker = egui::ComboBox::from_id_salt("console area")
            .selected_text(area_label(filter.area))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut filter.area, None, area_label(None));
                for area in Area::ALL {
                    ui.selectable_value(&mut filter.area, Some(area), area_label(Some(area)));
                }
            });
        focus_ring(ui, &picker.response.labelled_by(label.id));

        let label = ui.label(text::label(t!("console-search")));
        let field = ui
            .add(TextEdit::singleline(&mut self.search).desired_width(180.))
            .labelled_by(label.id);
        focus_ring(ui, &field);
        filter.search = self.search.to_ascii_lowercase();
        self.set_filter(filter);

        if ui.add(Button::ghost(&t!("console-copy")).small()).clicked() {
            ui.ctx().copy_text(self.text());
        }
        let mut save = None;
        if ui.add(Button::ghost(&t!("console-save")).small()).clicked() {
            save = Some(self.text());
        }
        if ui
            .add(Button::ghost(&t!("console-clear")).small())
            .clicked()
        {
            self.clear();
        }
        save
    }

    /// What the rows alone do not say.
    fn show_notes(&self, ui: &mut Ui) {
        let note = |ui: &mut Ui, colour: Color32, text: String| {
            ui.label(text::label(text).color(colour));
        };
        match &self.ending {
            Some(Ending::Failed(error)) => {
                let text = t!("console-ended-error", error = error.as_str());
                note(ui, DARK.danger_text, text);
            }
            Some(Ending::Lost) => note(ui, DARK.danger_text, t!("console-ended-lost")),
            None => {}
        }
        if let Some(later) = &self.paused {
            let text = t!("console-paused", count = later.count);
            note(ui, DARK.warning_text, text);
        }
        if self.dropped != 0 {
            let text = t!("console-dropped", count = self.dropped);
            note(ui, DARK.warning_text, text);
        }
        match &self.saved {
            Some(Ok(file)) => note(ui, DARK.muted, t!("console-saved", file = file.as_str())),
            Some(Err(error)) => {
                let text = t!("console-save-failed", error = error.as_str());
                note(ui, DARK.danger_text, text);
            }
            None => {}
        }
    }

    fn show_rows(&self, ui: &mut Ui) {
        let count = self.shown.len();
        if count == 0 {
            ui.label(text::help(if self.rows.is_empty() {
                t!("console-empty")
            } else {
                t!("console-no-match")
            }));
            return;
        }
        let font = text::MONO.font();
        let height = ui.fonts_mut(|fonts| fonts.row_height(&font));
        ui.spacing_mut().item_spacing.y = 0.;
        ScrollArea::both()
            .stick_to_bottom(true)
            .auto_shrink(false)
            .show_rows(ui, height, count, |ui, rows| {
                for &number in self.shown.range(rows) {
                    if let Some(row) = self.row(number) {
                        let job = row_job(row, &self.filter.search, &font);
                        ui.add(Label::new(job).extend());
                    }
                }
            });
    }
}

fn level_label(level: Level) -> String {
    match level {
        Level::Debug => t!("console-level-all"),
        Level::Info => t!("console-level-info"),
        Level::Warn => t!("console-level-warn"),
        Level::Error => t!("console-level-error"),
    }
}

/// An area has the name its lines carry.
fn area_label(area: Option<Area>) -> String {
    area.map_or_else(|| t!("console-area-all"), |area| area.name().into())
}

const fn level_colour(level: Level) -> Color32 {
    match level {
        Level::Debug => DARK.muted,
        Level::Info => DARK.text,
        Level::Warn => DARK.warning_text,
        Level::Error => DARK.danger_text,
    }
}

fn row_job(row: &Row, search: &str, font: &FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut add = |colour, background, text: &str| {
        let mut format = TextFormat::simple(font.clone(), colour);
        format.background = background;
        job.append(text, 0., format);
    };
    let [time, level, area] = row.prefix();
    let colour = level_colour(row.level);
    add(DARK.muted, Color32::TRANSPARENT, &time);
    add(colour, Color32::TRANSPARENT, &level);
    add(DARK.accent_text, Color32::TRANSPARENT, &area);
    for (found, text) in parts(&row.text, search) {
        let background = if found {
            DARK.warning_subtle
        } else {
            Color32::TRANSPARENT
        };
        add(colour, background, text);
    }
    job
}

/// `text` in pieces, those equal to `search` marked. `search` is in ASCII
/// lower case, which leaves every position as it is in `text`.
fn parts<'a>(text: &'a str, search: &str) -> Vec<(bool, &'a str)> {
    if search.is_empty() {
        return vec![(false, text)];
    }
    let lower = text.to_ascii_lowercase();
    let mut parts = Vec::new();
    let mut end = 0;
    for (start, found) in lower.match_indices(search) {
        if start > end {
            parts.push((false, &text[end..start]));
        }
        end = start + found.len();
        parts.push((true, &text[start..end]));
    }
    if end < text.len() {
        parts.push((false, &text[end..]));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(level: Level, area: Area, text: &str) -> Line {
        Line {
            ms: 12_345,
            level,
            area,
            text: text.into(),
        }
    }

    fn log(lines: &[(Level, Area, &str)]) -> ConsoleLog {
        let mut log = ConsoleLog::default();
        for &(level, area, text) in lines {
            log.push(&line(level, area, text));
        }
        log
    }

    fn filter(least: Level, area: Option<Area>, search: &str) -> Filter {
        Filter {
            least,
            area,
            search: search.into(),
        }
    }

    /// The shown rows without what stands before their text.
    fn shown(log: &ConsoleLog) -> Vec<String> {
        log.text().lines().map(|row| row[27..].to_owned()).collect()
    }

    #[test]
    fn a_line_has_its_time_level_and_area() {
        let log = log(&[(Level::Warn, Area::Audio, "No device\nTry again")]);
        assert_eq!(
            log.text(),
            "    12.345 WARN  audio     No device\n                           Try again\n"
        );
    }

    #[test]
    fn filters_by_level_area_and_text() {
        let mut log = log(&[
            (Level::Debug, Area::Firmware, "Read One.bin"),
            (Level::Info, Area::Start, "Start one"),
            (Level::Error, Area::Start, "Two failed"),
        ]);
        log.set_filter(filter(Level::Info, None, ""));
        assert_eq!(shown(&log), ["Start one", "Two failed"]);
        log.set_filter(filter(Level::Debug, Some(Area::Firmware), ""));
        assert_eq!(shown(&log), ["Read One.bin"]);
        log.set_filter(filter(Level::Debug, None, "one"));
        assert_eq!(shown(&log), ["Read One.bin", "Start one"]);
        // New lines go through the same filter.
        log.push(&line(Level::Info, Area::App, "Nothing"));
        log.push(&line(Level::Info, Area::App, "ONE more"));
        assert_eq!(shown(&log), ["Read One.bin", "Start one", "ONE more"]);
    }

    #[test]
    fn a_pause_keeps_the_view_and_loses_no_line() {
        let mut log = log(&[(Level::Info, Area::App, "one")]);
        log.pause();
        log.push(&line(Level::Info, Area::App, "two"));
        assert_eq!(shown(&log), ["one"]);
        log.resume();
        assert_eq!(shown(&log), ["one", "two"]);
    }

    #[test]
    fn a_long_pause_keeps_the_view_too() {
        let mut log = log(&[(Level::Info, Area::App, "one")]);
        log.pause();
        for number in 0..KEPT + 10 {
            log.push(&line(Level::Info, Area::App, &format!("row {number}")));
        }
        assert_eq!(shown(&log), ["one"]);
        assert_eq!(
            log.paused.as_ref().map(|later| later.count),
            Some(KEPT as u64 + 10)
        );
        // The filter goes on working on the rows of the view.
        log.set_filter(filter(Level::Error, None, ""));
        assert!(shown(&log).is_empty());
        log.set_filter(filter(Level::Debug, None, ""));
        assert_eq!(shown(&log), ["one"]);
        log.resume();
        assert_eq!(log.rows.len(), KEPT);
        assert_eq!(shown(&log).first().map(String::as_str), Some("row 10"));
    }

    #[test]
    fn the_oldest_rows_go_first() {
        let mut log = ConsoleLog::default();
        log.set_filter(filter(Level::Debug, None, "5"));
        for number in 0..KEPT + 10 {
            log.push(&line(Level::Info, Area::App, &format!("row {number}")));
        }
        assert_eq!(log.rows.len(), KEPT);
        let rows = shown(&log);
        assert_eq!(rows.first().map(String::as_str), Some("row 15"));
        assert!(log.shown.len() < KEPT);
        log.set_filter(filter(Level::Debug, None, ""));
        assert_eq!(shown(&log).first().map(String::as_str), Some("row 10"));
        assert_eq!(log.shown.len(), KEPT);
    }

    #[test]
    fn clearing_keeps_the_pause_and_later_lines() {
        let mut log = log(&[(Level::Info, Area::App, "one")]);
        log.pause();
        log.clear();
        log.push(&line(Level::Info, Area::App, "two"));
        assert!(shown(&log).is_empty());
        log.resume();
        assert_eq!(shown(&log), ["two"]);
    }

    #[test]
    fn missing_lines_and_the_end_are_written_where_they_happen() {
        let mut log = log(&[(Level::Info, Area::App, "one")]);
        log.dropped(3);
        log.dropped(4);
        log.end(Ending::Failed("No video".into()));
        log.end(Ending::Lost);
        let rows = shown(&log);
        assert_eq!(rows.len(), 4);
        assert!(rows[1].starts_with("3 lines"));
        assert!(rows[3].ends_with("No video"));
        assert_eq!(log.dropped, 7);
        assert_eq!(log.ending(), Some(&Ending::Failed("No video".into())));
    }

    #[test]
    fn a_search_marks_what_it_finds() {
        assert_eq!(
            parts("\u{c9}One one", "one"),
            [
                (false, "\u{c9}"),
                (true, "One"),
                (false, " "),
                (true, "one")
            ]
        );
        assert_eq!(parts("text", ""), [(false, "text")]);
        assert_eq!(parts("text", "no"), [(false, "text")]);
    }

    #[test]
    fn every_state_draws() {
        let ctx = egui::Context::default();
        crate::design::install(&ctx);
        let mut log = ConsoleLog::default();
        let draw = |log: &mut ConsoleLog| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(log.show(ui).is_none());
            });
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        };
        draw(&mut log);
        for level in Level::ALL {
            log.push(&line(level, Area::Start, "one\ntwo"));
        }
        log.pause();
        log.dropped(2);
        log.saved(Err("No space".into()));
        draw(&mut log);
        log.end(Ending::Lost);
        log.search = "o".into();
        log.saved(Ok("~/console.txt".into()));
        draw(&mut log);
        assert_eq!(log.filter.search, "o");
        log.search = "missing".into();
        draw(&mut log);
        draw(&mut log);
    }
}
