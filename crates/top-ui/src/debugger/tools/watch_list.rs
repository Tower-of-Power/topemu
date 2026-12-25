// SPDX-License-Identifier: MPL-2.0
//! RAM watch: physical addresses and the values they hold now.
//!
//! A row names a storage, a byte offset and a format. Its value is read with
//! [`Probe::peek`], which has no side effect, each time the panel is drawn. The
//! application draws from a captured view, so [`WatchList::bytes`] tells the
//! next capture what to read, and a new row has its value one capture later. A
//! row also shows the value it held before its last change. A freeze goes
//! through the debugger's freeze table, like one from a search result, and a
//! new value through the debugger's memory edits.
//!
//! The list can also stay on screen in a small window that only shows the
//! values, with the debugger closed.
//!
//! The list goes out and comes in as text, one row on each line. The columns
//! are separated by tabs: storage name, hexadecimal offset, width in bits,
//! `big` or `little`, `unsigned` or `signed`, label. The label may be missing.
//! The storage names are the ones the system shows, so a list belongs to the
//! system that wrote it. The application keeps this text for each game.

use egui::{Button, ComboBox, TextEdit, Ui, Window};
use top_host_api::{
    AddressSpace, MemorySearchEndian as Endian, MemorySearchFormat, MemorySearchSignedness as Sign,
    MemorySearchWidth as Width, Probe, WorkspaceCommand as Action,
};

use super::super::{parse_address, space_digits};
use super::search::{input, storage};

/// The rows the list holds at most.
const MAX_WATCHES: usize = 64;
/// The characters a label holds at most.
const MAX_LABEL: usize = 24;
/// The characters an import reads at most.
const MAX_IMPORT: usize = 16 * 1024;

struct Watch {
    space: AddressSpace,
    /// The storage name, which the text form needs without a probe.
    name: &'static str,
    address: u64,
    format: MemorySearchFormat,
    label: String,
    /// What the last read gave. `None` if the probe refused it.
    value: Option<i64>,
    /// The value before the last change.
    before: Option<i64>,
    /// Show the values in hexadecimal.
    hex: bool,
    /// The new value being typed.
    entry: String,
}

/// What an import did with the lines that were not empty.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Imported {
    added: usize,
    /// Rows the list already had, or had no room for.
    skipped: usize,
    /// Lines that name no storage of this system or are not a row.
    invalid: usize,
}

pub(super) struct WatchList {
    rows: Vec<Watch>,
    space: Option<AddressSpace>,
    address: String,
    label: String,
    format: MemorySearchFormat,
    /// The text to import, and what the last import did.
    import: String,
    imported: Option<Imported>,
    /// Kept text that waits for the first probe that is shown.
    kept: Option<String>,
    /// The text of the list as it was read back.
    read: String,
    /// Show the values in a small window over the picture.
    pub(super) overlay: bool,
}

impl Default for WatchList {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            space: None,
            address: "0".into(),
            label: String::new(),
            format: MemorySearchFormat {
                width: Width::Byte,
                endian: Endian::Big,
                signedness: Sign::Unsigned,
            },
            import: String::new(),
            imported: None,
            kept: None,
            read: String::new(),
            overlay: false,
        }
    }
}

/// The number that `bytes` hold in `format`. `bytes` has the width of the
/// format, which is at most four.
fn decode(format: MemorySearchFormat, bytes: &[u8]) -> i64 {
    let join = |bits: u32, byte: &u8| (bits << 8) | u32::from(*byte);
    let bits = match format.endian {
        Endian::Big => bytes.iter().fold(0, join),
        Endian::Little => bytes.iter().rev().fold(0, join),
    };
    let value = i64::from(bits);
    let half = 1_i64 << (8 * bytes.len().clamp(1, 4) - 1);
    if format.signedness == Sign::Signed && value >= half {
        value - 2 * half
    } else {
        value
    }
}

/// One more than the largest unsigned number of this width.
fn modulus(width: Width) -> i64 {
    1 << (8 * width.bytes())
}

/// The bytes that hold `value` in `format`, or `None` if it does not fit.
/// A number from half the range up is a bit pattern in a signed format only
/// if `pattern` says so.
fn encode(format: MemorySearchFormat, value: i64, pattern: bool) -> Option<Vec<u8>> {
    let modulus = modulus(format.width);
    let range = match format.signedness {
        Sign::Signed if !pattern => -modulus / 2..modulus / 2,
        _ => 0..modulus,
    };
    if !range.contains(&value) {
        return None;
    }
    let bytes = value.rem_euclid(modulus).to_be_bytes();
    let mut bytes = bytes[bytes.len() - format.width.bytes()..].to_vec();
    if format.endian == Endian::Little {
        bytes.reverse();
    }
    Some(bytes)
}

/// The bytes for a typed value: decimal, or a bit pattern after `$` or `0x`.
fn typed(format: MemorySearchFormat, text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.starts_with('$') || text.starts_with("0x") || text.starts_with("0X") {
        encode(format, i64::try_from(parse_address(text)?).ok()?, true)
    } else {
        encode(format, text.parse().ok()?, false)
    }
}

/// `value` as the row shows it. Hexadecimal is the bit pattern.
fn shown(format: MemorySearchFormat, value: i64, hex: bool) -> String {
    if hex {
        let digits = 2 * format.width.bytes();
        format!("${:0digits$X}", value.rem_euclid(modulus(format.width)))
    } else {
        value.to_string()
    }
}

/// One line of a list: storage name, offset, format and label.
fn parse_row(line: &str) -> Option<(&str, u64, MemorySearchFormat, &str)> {
    let mut columns = line.splitn(6, '\t').map(str::trim);
    let name = columns.next()?;
    let address = parse_address(columns.next()?)?;
    let width = match columns.next()? {
        "8" => Width::Byte,
        "16" => Width::Word,
        "32" => Width::Long,
        _ => return None,
    };
    let endian = match columns.next()? {
        "big" => Endian::Big,
        "little" => Endian::Little,
        _ => return None,
    };
    let signedness = match columns.next()? {
        "unsigned" => Sign::Unsigned,
        "signed" => Sign::Signed,
        _ => return None,
    };
    let format = MemorySearchFormat {
        width,
        endian,
        signedness,
    };
    Some((name, address, format, columns.next().unwrap_or_default()))
}

fn write_row(name: &str, address: u64, format: MemorySearchFormat, label: &str) -> String {
    let endian = match format.endian {
        Endian::Big => "big",
        Endian::Little => "little",
    };
    let sign = match format.signedness {
        Sign::Unsigned => "unsigned",
        Sign::Signed => "signed",
    };
    let bits = 8 * format.width.bytes();
    // A tab or a line break in a label would read back as a column or a row.
    let label = label.replace(char::is_control, " ");
    format!("{name}\t${address:X}\t{bits}\t{endian}\t{sign}\t{label}\n")
}

/// Whether a value of this width at `address` lies inside `space`.
fn fits(probe: &dyn Probe, space: AddressSpace, address: u64, width: Width) -> bool {
    probe
        .memory_len(space)
        .and_then(|len| len.checked_sub(width.bytes() as u64))
        .is_some_and(|last| address <= last)
}

fn read(probe: &dyn Probe, watch: &Watch) -> Option<i64> {
    let mut bytes = [0; 4];
    let bytes = &mut bytes[..watch.format.width.bytes()];
    probe.peek(watch.space, watch.address, bytes).ok()?;
    Some(decode(watch.format, bytes))
}

fn width(width: Width) -> &'static str {
    match width {
        Width::Byte => "8 bit",
        Width::Word => "16 bit",
        Width::Long => "32 bit",
    }
}

impl WatchList {
    /// Add a row, unless the list is full or has the same one. Returns
    /// whether it was added.
    pub(super) fn add(
        &mut self,
        probe: &dyn Probe,
        space: AddressSpace,
        address: u64,
        format: MemorySearchFormat,
        label: String,
    ) -> bool {
        let known = self
            .rows
            .iter()
            .any(|row| (row.space, row.address, row.format) == (space, address, format));
        if known || self.rows.len() >= MAX_WATCHES {
            return false;
        }
        self.rows.push(Watch {
            space,
            name: storage(probe, space),
            address,
            format,
            label,
            value: None,
            before: None,
            hex: false,
            entry: String::new(),
        });
        true
    }

    /// The storage, address and length of every row.
    pub(super) fn bytes(&self) -> Vec<(AddressSpace, u64, usize)> {
        self.rows
            .iter()
            .map(|row| (row.space, row.address, row.format.width.bytes()))
            .collect()
    }

    /// Read every row where the machine stands.
    fn sample(&mut self, probe: &dyn Probe) {
        for row in &mut self.rows {
            let value = read(probe, row);
            if value != row.value {
                if row.value.is_some() {
                    row.before = row.value;
                }
                row.value = value;
            }
        }
    }

    /// The rows as text, in the order of the list.
    fn export(&self) -> String {
        self.rows
            .iter()
            .map(|row| write_row(row.name, row.address, row.format, &row.label))
            .collect()
    }

    /// Replace the list by the one that was kept for this game. The rows are
    /// read when the panel is next drawn, because the names need a probe.
    pub(super) fn restore(&mut self, text: String) {
        self.rows.clear();
        self.imported = None;
        self.kept = Some(text);
        self.read.clear();
    }

    /// The text to keep, if the user changed the list since it was restored.
    pub(super) fn changed(&self) -> Option<String> {
        // Text that no panel has read yet is still what is stored.
        if self.kept.is_some() {
            return None;
        }
        let text = self.export();
        (text != self.read).then_some(text)
    }

    /// Read the kept text. Rows this console cannot show are left out, and
    /// that alone does not count as a change. A view captured before the list
    /// was on screen names no storage, so the text waits for the next one.
    fn take_kept(&mut self, probe: &dyn Probe) {
        if probe.searchable_spaces().is_empty() {
            return;
        }
        if let Some(text) = self.kept.take() {
            self.import(probe, &text);
            self.read = self.export();
        }
    }

    /// Add the rows that `text` holds.
    fn import(&mut self, probe: &dyn Probe, text: &str) -> Imported {
        let spaces = probe.searchable_spaces();
        let mut result = Imported::default();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let row = parse_row(line).and_then(|(name, address, format, label)| {
                let space = spaces
                    .iter()
                    .copied()
                    .find(|&space| storage(probe, space) == name)?;
                fits(probe, space, address, format.width).then_some((space, address, format, label))
            });
            let Some((space, address, format, label)) = row else {
                result.invalid += 1;
                continue;
            };
            let label = label.chars().take(MAX_LABEL).collect();
            if self.add(probe, space, address, format, label) {
                result.added += 1;
            } else {
                result.skipped += 1;
            }
        }
        result
    }

    fn exchange(&mut self, ui: &mut Ui, probe: &dyn Probe) {
        ui.collapsing("Import and export", |ui| {
            if ui
                .add_enabled(!self.rows.is_empty(), Button::new("Copy watch list"))
                .clicked()
            {
                ui.ctx().copy_text(self.export());
            }
            let title = ui.label("Watch list to import");
            ui.add(
                TextEdit::multiline(&mut self.import)
                    .desired_rows(3)
                    .char_limit(MAX_IMPORT),
            )
            .labelled_by(title.id);
            let ready = !self.import.trim().is_empty();
            if ui
                .add_enabled(ready, Button::new("Import watch list"))
                .clicked()
            {
                let text = std::mem::take(&mut self.import);
                self.imported = Some(self.import(probe, &text));
            }
            if let Some(result) = self.imported {
                ui.label(format!(
                    "{} added, {} already listed or without room, {} not valid here",
                    result.added, result.skipped, result.invalid
                ));
            }
        });
    }

    fn form(&mut self, ui: &mut Ui, probe: &dyn Probe) {
        let spaces = probe.searchable_spaces();
        let Some(&first) = spaces.first() else {
            return;
        };
        let known = self.space.filter(|space| spaces.contains(space));
        let mut selected = known.unwrap_or(first);
        ui.horizontal_wrapped(|ui| {
            ComboBox::new("watch storage", "Watch storage")
                .selected_text(storage(probe, selected))
                .show_ui(ui, |ui| {
                    for &id in &spaces {
                        ui.selectable_value(&mut selected, id, storage(probe, id));
                    }
                });
            input(ui, "Watch hex offset", &mut self.address);
            input(ui, "Watch label", &mut self.label);
        });
        self.space = Some(selected);
        ui.horizontal_wrapped(|ui| {
            ComboBox::new("watch width", "Watch width")
                .selected_text(width(self.format.width))
                .show_ui(ui, |ui| {
                    for choice in [Width::Byte, Width::Word, Width::Long] {
                        ui.selectable_value(&mut self.format.width, choice, width(choice));
                    }
                });
            let mut signed = self.format.signedness == Sign::Signed;
            ui.checkbox(&mut signed, "Watch signed");
            self.format.signedness = if signed { Sign::Signed } else { Sign::Unsigned };
            let mut little = self.format.endian == Endian::Little;
            ui.checkbox(&mut little, "Watch little-endian");
            self.format.endian = if little { Endian::Little } else { Endian::Big };
            let address = parse_address(&self.address)
                .filter(|&address| fits(probe, selected, address, self.format.width));
            let room = self.rows.len() < MAX_WATCHES;
            let add = ui.add_enabled(address.is_some() && room, Button::new("Add watch"));
            if let Some(address) = address.filter(|_| add.clicked()) {
                let label = std::mem::take(&mut self.label);
                self.add(probe, selected, address, self.format, label);
            }
        });
    }

    /// Draw the values in a small window. It takes no edits, so nothing here
    /// can change the game.
    pub(super) fn show_overlay(&mut self, ui: &Ui, probe: &dyn Probe) {
        if !self.overlay {
            return;
        }
        self.take_kept(probe);
        self.sample(probe);
        let rows = &self.rows;
        Window::new("RAM watch")
            .id(egui::Id::unique("ram watch overlay"))
            .open(&mut self.overlay)
            .fade_in(false)
            .fade_out(false)
            .default_width(220.)
            .show(ui.ctx(), |ui| {
                if rows.is_empty() {
                    ui.weak("The watch list is empty.");
                    return;
                }
                egui::Grid::new("ram watch values")
                    .striped(true)
                    .show(ui, |ui| {
                        for row in rows {
                            if row.label.is_empty() {
                                ui.monospace(format!("{} ${:X}", row.name, row.address));
                            } else {
                                ui.label(row.label.as_str());
                            }
                            match row.value {
                                Some(value) => ui.monospace(shown(row.format, value, row.hex)),
                                None => ui.weak("not readable"),
                            };
                            ui.end_row();
                        }
                    });
            });
    }

    /// Draw the list below the search. Returns the freeze or the write the
    /// user asked for.
    pub(super) fn show(&mut self, ui: &mut Ui, probe: &dyn Probe, running: bool) -> Option<Action> {
        ui.separator();
        ui.heading("RAM watch");
        self.take_kept(probe);
        self.form(ui, probe);
        self.exchange(ui, probe);
        ui.checkbox(&mut self.overlay, "Keep watch list on screen");
        if self.rows.is_empty() {
            ui.weak("Add an address here, or use Watch on a search result.");
            return None;
        }
        self.sample(probe);
        let editable = probe.editable_spaces();
        let mut action = None;
        let mut removed = None;
        egui::Grid::new("ram watch").striped(true).show(ui, |ui| {
            for (index, row) in self.rows.iter_mut().enumerate() {
                let digits = space_digits(probe, row.space, row.address);
                let address = format!("${:0digits$X}", row.address);
                let label = ui.add(
                    TextEdit::singleline(&mut row.label)
                        .desired_width(90.)
                        .char_limit(MAX_LABEL)
                        .hint_text("Label"),
                );
                ui.ctx().accesskit_node_builder(label.id, |node| {
                    node.set_label(format!("Label of watch {address}"));
                });
                ui.label(row.name);
                ui.monospace(address.as_str());
                ui.label(width(row.format.width));
                match row.value {
                    Some(value) => ui.monospace(shown(row.format, value, row.hex)),
                    None => ui.weak("not readable"),
                };
                match row.before {
                    Some(before) => ui.weak(format!("was {}", shown(row.format, before, row.hex))),
                    None => ui.weak(""),
                };
                let hex = ui.checkbox(&mut row.hex, "Hex");
                ui.ctx().accesskit_node_builder(hex.id, |node| {
                    node.set_label(format!("Show watch {address} in hexadecimal"));
                });
                let change = !running && row.value.is_some() && editable.contains(&row.space);
                let entry = ui.add_enabled(
                    change,
                    TextEdit::singleline(&mut row.entry)
                        .desired_width(70.)
                        .char_limit(12)
                        .hint_text("New value"),
                );
                ui.ctx().accesskit_node_builder(entry.id, |node| {
                    node.set_label(format!("New value of watch {address}"));
                });
                let bytes = typed(row.format, &row.entry);
                let write = ui.add_enabled(change && bytes.is_some(), Button::new("Write"));
                ui.ctx().accesskit_node_builder(write.id, |node| {
                    node.set_label(format!("Write watch {address}"));
                });
                if let Some(bytes) = bytes.filter(|_| write.clicked()) {
                    action = Some(Action::Write(row.space, row.address, bytes));
                    row.entry.clear();
                }
                let freeze = ui.add_enabled(change, Button::new("Freeze"));
                ui.ctx().accesskit_node_builder(freeze.id, |node| {
                    node.set_label(format!("Freeze watch {address}"));
                });
                if freeze.clicked() {
                    let len = row.format.width.bytes() as u64;
                    action = Some(Action::Freeze(row.space, row.address, len));
                }
                let remove = ui.button("Remove");
                ui.ctx().accesskit_node_builder(remove.id, |node| {
                    node.set_label(format!("Remove watch {address}"));
                });
                if remove.clicked() {
                    removed = Some(index);
                }
                ui.end_row();
            }
        });
        if let Some(index) = removed {
            self.rows.remove(index);
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Endian, MemorySearchFormat, Sign, WatchList, Width, decode, encode, parse_row, shown,
        typed, write_row,
    };

    const fn format(width: Width, endian: Endian, signedness: Sign) -> MemorySearchFormat {
        MemorySearchFormat {
            width,
            endian,
            signedness,
        }
    }

    #[test]
    fn a_value_follows_width_byte_order_and_sign() {
        let bytes = [0x80, 0x01, 0x02, 0xff];
        let unsigned = |width, endian| format(width, endian, Sign::Unsigned);
        let signed = |width, endian| format(width, endian, Sign::Signed);
        assert_eq!(
            decode(unsigned(Width::Byte, Endian::Big), &bytes[..1]),
            0x80
        );
        assert_eq!(decode(signed(Width::Byte, Endian::Big), &bytes[..1]), -128);
        assert_eq!(
            decode(unsigned(Width::Word, Endian::Big), &bytes[..2]),
            0x8001
        );
        assert_eq!(
            decode(unsigned(Width::Word, Endian::Little), &bytes[..2]),
            0x0180
        );
        assert_eq!(
            decode(signed(Width::Word, Endian::Big), &bytes[..2]),
            -32767
        );
        assert_eq!(
            decode(signed(Width::Word, Endian::Little), &bytes[..2]),
            0x0180
        );
        assert_eq!(
            decode(unsigned(Width::Long, Endian::Big), &bytes),
            0x8001_02ff
        );
        assert_eq!(
            decode(unsigned(Width::Long, Endian::Little), &bytes),
            0xff02_0180
        );
        assert_eq!(
            decode(signed(Width::Long, Endian::Little), &bytes),
            -0x00fd_fe80
        );
        assert_eq!(
            decode(signed(Width::Long, Endian::Big), &bytes),
            -0x7ffe_fd01
        );
    }

    #[test]
    fn a_typed_value_is_written_as_it_is_read() {
        for (width, value) in [
            (Width::Byte, -2_i64),
            (Width::Word, -300),
            (Width::Long, -70_000),
            (Width::Long, 70_000),
        ] {
            for endian in [Endian::Big, Endian::Little] {
                let format = format(width, endian, Sign::Signed);
                let bytes = typed(format, &value.to_string()).unwrap();
                assert_eq!(bytes.len(), width.bytes());
                assert_eq!(decode(format, &bytes), value);
                // The hexadecimal form is the bit pattern, and reads back.
                assert_eq!(typed(format, &shown(format, value, true)), Some(bytes));
            }
        }
        let word = format(Width::Word, Endian::Little, Sign::Unsigned);
        assert_eq!(typed(word, " 0x1234 "), Some(vec![0x34, 0x12]));
        assert_eq!(shown(word, 0x12, true), "$0012");
        assert_eq!(shown(word, 0x12, false), "18");
    }

    #[test]
    fn a_value_outside_the_format_is_refused() {
        let signed = format(Width::Byte, Endian::Big, Sign::Signed);
        let unsigned = format(Width::Byte, Endian::Big, Sign::Unsigned);
        assert_eq!(encode(signed, 128, false), None);
        assert_eq!(encode(signed, 128, true), Some(vec![0x80]));
        assert_eq!(encode(signed, -129, false), None);
        assert_eq!(encode(unsigned, -1, false), None);
        assert_eq!(encode(unsigned, 256, false), None);
        for text in ["", "$", "$100", "ten", "$-1"] {
            assert_eq!(typed(unsigned, text), None, "{text}");
        }
    }

    #[test]
    fn a_row_reads_back_from_its_text() {
        let format = format(Width::Word, Endian::Little, Sign::Signed);
        let line = write_row("Work RAM", 0x1f0, format, "lives\tleft");
        assert_eq!(line, "Work RAM\t$1F0\t16\tlittle\tsigned\tlives left\n");
        assert_eq!(
            parse_row(line.trim_end()),
            Some(("Work RAM", 0x1f0, format, "lives left"))
        );
        assert_eq!(
            parse_row("Work RAM\t1F0\t16\tlittle\tsigned"),
            Some(("Work RAM", 0x1f0, format, ""))
        );
        for line in [
            "Work RAM",
            "Work RAM\tzz\t16\tlittle\tsigned",
            "Work RAM\t0\t24\tlittle\tsigned",
            "Work RAM\t0\t16\tmiddle\tsigned",
            "Work RAM\t0\t16\tlittle\tmaybe",
        ] {
            assert_eq!(parse_row(line), None, "{line}");
        }
    }

    #[test]
    fn a_kept_list_that_no_panel_showed_is_not_written_again() {
        let mut list = WatchList::default();
        assert_eq!(list.changed(), None);
        list.restore("Work RAM\t$7\t8\tlittle\tunsigned\tlives\n".into());
        assert_eq!(list.changed(), None);
    }
}
