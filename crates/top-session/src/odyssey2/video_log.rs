// SPDX-License-Identifier: MPL-2.0
//! Register writes to the video chip in one field, and what each half dot
//! shows.
//!
//! The log keeps the chip as it was at the first cut and every write after
//! it. A copy of the chip that takes the same writes at the same half dots
//! draws the same picture, so the classes of the objects need no work while
//! the console runs. Reads change only the status, the collisions and the
//! interrupt, which the picture does not use, and are left out.

use alloc::{vec, vec::Vec};

use top_core::{
    Time,
    odyssey2::{
        Machine,
        cpu::EXTERNAL_STATES,
        video::{
            CharacterRom, HBLANK_START, I8244, LAST_PICTURE_LINE, Model, Registers, canonical,
            control, decode,
        },
    },
};
use top_host_api::{Odyssey2VideoLogView, Odyssey2VideoWrite};

/// States of a machine cycle of the 8048.
const STATES: u64 = 5;
const LINES: u16 = LAST_PICTURE_LINE + 1;

#[derive(Clone, Copy)]
struct Write {
    /// Start of the machine cycle.
    cycle: u64,
    pc: Option<u16>,
    address: u8,
    value: u8,
}

/// The writes since a cut. A field has fewer than 4,000 machine cycles that
/// can write, so the log needs no other limit.
#[derive(Default)]
pub(super) struct VideoLog {
    /// Tick of the first cut and the chip there.
    start: Option<(u64, Registers)>,
    writes: Vec<Write>,
}

/// Half dots that the chip has drawn since power-on, near `tick`.
fn drawn(tick: u64, half_dot: u64, chip: &Registers) -> u64 {
    let line = u64::from(chip.model.half_dots());
    let field = line * u64::from(chip.model.lines());
    let position = u64::from(chip.line) * line + u64::from(chip.half_dot);
    let floor = tick / half_dot;
    floor + (position + field - floor % field) % field
}

/// Line and half dot of the half dot with this number, from 0 at power-on.
fn position(model: Model, number: u64) -> (u16, u16) {
    let line = u64::from(model.half_dots());
    let on_line = u16::try_from(number % line).unwrap_or(u16::MAX);
    let lines = number / line % u64::from(model.lines());
    (u16::try_from(lines).unwrap_or(u16::MAX), on_line)
}

impl VideoLog {
    /// Forgets the writes and starts at a cut.
    pub(super) fn begin(&mut self, cut: Time, chip: &I8244) {
        self.writes.clear();
        self.start = Some((cut.edge, *chip.registers()));
    }

    pub(super) fn len(&self) -> usize {
        self.writes.len()
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.writes.truncate(len);
    }

    pub(super) fn record(&mut self, cycle: u64, pc: Option<u32>, address: u8, value: u8) {
        self.writes.push(Write {
            cycle,
            pc: pc.and_then(|pc| u16::try_from(pc).ok()),
            address,
            value,
        });
    }

    /// Draws the logged interval again up to `cut`, where the chip of the
    /// console is. `half_dot` gets the chip after each half dot with
    /// the colour, without the luminance line of the console. Returns the
    /// writes.
    fn replay(
        &self,
        machine: &Machine,
        cut: Time,
        mut half_dot: impl FnMut(&Registers, Option<u8>),
    ) -> Vec<Odyssey2VideoWrite> {
        let console = machine.video();
        let rom: CharacterRom = *console.character_rom();
        let mut chip = I8244::new(console.model(), rom);
        let Some((start, first)) = &self.start else {
            return Vec::new();
        };
        if chip.restore(first).is_err() {
            return Vec::new();
        }
        let grid = machine.timebase();
        let period = grid.half_dot();
        let mut count = drawn(*start, period, first);
        let mut run = |chip: &mut I8244, end: u64| {
            while count < end {
                let colour = chip.half_clock();
                half_dot(chip.registers(), colour);
                count += 1;
            }
        };
        let strobe = u64::from(EXTERNAL_STATES) * grid.machine_cycle() / STATES;
        let writes = self
            .writes
            .iter()
            .map(|write| {
                // The half dot of the same tick comes first.
                let end = (write.cycle + strobe) / period + 1;
                run(&mut chip, end);
                let register = decode(write.address);
                let on = chip.registers().control;
                let ignored = register.locked_by_foreground() && on & control::FOREGROUND != 0
                    || register.locked_by_grid() && on & control::GRID != 0;
                chip.write(write.address, write.value);
                let (line, half_dot) = position(console.model(), end + 1);
                Odyssey2VideoWrite {
                    line,
                    half_dot,
                    pc: write.pc,
                    register: canonical(write.address),
                    value: write.value,
                    ignored,
                }
            })
            .collect();
        run(&mut chip, drawn(cut.edge, period, console.registers()));
        writes
    }

    pub(super) fn view(&self, machine: &Machine, cut: Time) -> Odyssey2VideoLogView {
        let mut classes = vec![0; usize::from(HBLANK_START) * usize::from(LINES)];
        let writes = self.replay(machine, cut, |chip, colour| {
            if colour.is_some() {
                let row = usize::from(chip.line) * usize::from(HBLANK_START);
                if let Some(cell) = classes.get_mut(row + usize::from(chip.half_dot)) {
                    *cell = chip.previous_classes;
                }
            }
        });
        Odyssey2VideoLogView {
            writes,
            columns: HBLANK_START,
            lines: LINES,
            classes,
        }
    }

    /// The colours of the interval, by line and half dot.
    #[cfg(test)]
    pub(super) fn colours(&self, machine: &Machine, cut: Time) -> Vec<(u16, u16, Option<u8>)> {
        let mut colours = Vec::new();
        self.replay(machine, cut, |chip, colour| {
            colours.push((chip.line, chip.half_dot, colour));
        });
        colours
    }
}
