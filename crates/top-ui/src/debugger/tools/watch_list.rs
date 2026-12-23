// SPDX-License-Identifier: MPL-2.0
//! RAM watch: physical addresses and the values they hold now.
//!
//! A row names a storage, a byte offset and a format. Its value is read with
//! [`Probe::peek`], which has no side effect, each time the panel is drawn. A
//! row also shows the value it held before its last change. A freeze goes
//! through the debugger's freeze table, like one from a search result.

use egui::{Button, ComboBox, TextEdit, Ui};
use top_host_api::{
    AddressSpace, MemorySearchEndian as Endian, MemorySearchFormat, MemorySearchSignedness as Sign,
    MemorySearchWidth as Width, Probe, WorkspaceCommand as Action,
};

use super::super::{parse_address, space_digits};
use super::search::{input, storage};

/// The rows the list holds at most.
const MAX_WATCHES: usize = 64;

struct Watch {
    space: AddressSpace,
    address: u64,
    format: MemorySearchFormat,
    label: String,
    /// What the last read gave. `None` if the probe refused it.
    value: Option<i64>,
    /// The value before the last change.
    before: Option<i64>,
}

pub(super) struct WatchList {
    rows: Vec<Watch>,
    space: Option<AddressSpace>,
    address: String,
    label: String,
    format: MemorySearchFormat,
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
            address,
            format,
            label,
            value: None,
            before: None,
        });
        true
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

    /// Whether a value of the chosen width at `address` lies inside `space`.
    fn fits(&self, probe: &dyn Probe, space: AddressSpace, address: u64) -> bool {
        let width = self.format.width.bytes() as u64;
        probe
            .memory_len(space)
            .and_then(|len| len.checked_sub(width))
            .is_some_and(|last| address <= last)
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
            let address =
                parse_address(&self.address).filter(|&address| self.fits(probe, selected, address));
            let room = self.rows.len() < MAX_WATCHES;
            let add = ui.add_enabled(address.is_some() && room, Button::new("Add watch"));
            if let Some(address) = address.filter(|_| add.clicked()) {
                let label = std::mem::take(&mut self.label);
                self.add(selected, address, self.format, label);
            }
        });
    }

    /// Draw the list below the search. Returns the freeze the user asked for.
    pub(super) fn show(&mut self, ui: &mut Ui, probe: &dyn Probe, running: bool) -> Option<Action> {
        ui.separator();
        ui.heading("RAM watch");
        self.form(ui, probe);
        if self.rows.is_empty() {
            ui.weak("Add an address here, or use Watch on a search result.");
            return None;
        }
        self.sample(probe);
        let mut action = None;
        let mut removed = None;
        egui::Grid::new("ram watch").striped(true).show(ui, |ui| {
            for (index, row) in self.rows.iter_mut().enumerate() {
                let digits = space_digits(probe, row.space, row.address);
                let address = format!("${:0digits$X}", row.address);
                let label = ui.add(
                    TextEdit::singleline(&mut row.label)
                        .desired_width(90.)
                        .char_limit(24)
                        .hint_text("Label"),
                );
                ui.ctx().accesskit_node_builder(label.id, |node| {
                    node.set_label(format!("Label of watch {address}"));
                });
                ui.label(storage(probe, row.space));
                ui.monospace(address.as_str());
                ui.label(width(row.format.width));
                match row.value {
                    Some(value) => ui.monospace(value.to_string()),
                    None => ui.weak("not readable"),
                };
                match row.before {
                    Some(before) => ui.weak(format!("was {before}")),
                    None => ui.weak(""),
                };
                let freeze = ui.add_enabled(!running && row.value.is_some(), Button::new("Freeze"));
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
    use super::{Endian, MemorySearchFormat, Sign, Width, decode};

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
}
