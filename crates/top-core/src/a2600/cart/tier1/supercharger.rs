// SPDX-License-Identifier: MPL-2.0
//! The Supercharger board: three RAM banks, the BIOS and the cassette input
//! (cartridge specification notes 12 and 13, with the readings of note 19).
//!
//! The board has no state of its own beside the shared cartridge latches, which
//! this scheme reads as follows.
//!
//! | Field | Supercharger meaning |
//! |---|---|
//! | `rom[0]` | Control byte: D7–5 delay, D4–2 map, D1 write enable, D0 BIOS off |
//! | `last_data` | Held byte, the next control value or RAM data |
//! | `last_addr` | Physical address of the previous cycle |
//! | `flags` | Bit 0 write armed, bits 3–1 address changes since the latch, bit 4 tape playing |
//! | `stamp` | Tick at which the tape was last set playing, zero while stopped |
//! | `mark` | Tape sample under the head at `stamp`, or at rest while stopped |
//! | `seg[0]` | Load the tape was last cued to |
//! | `seg[1]` | Count of BIOS loader entries, wrapping |

use alloc::boxed::Box;
use top_6502::{AccessKind, Direction, Proposal};
use top_state::{MemBlock, MemClass, MemId, file::PowerOn};

use super::{BankWindow, Latches, Mapper, MapperError, Scheme, ram_window, rom_window};
use crate::a2600::cart::tape::{Tape, TapeKey, TapeStatus};

pub(super) const BIOS_LEN: usize = 2048;
const BANK: usize = 2048;
pub(super) const RAM_LEN: usize = 3 * BANK;

/// Control byte bits.
const POWER_OFF: u8 = 1;
const WRITE_ENABLE: u8 = 2;

/// `Latches::flags` bits.
const ARMED: u8 = 1;
const COUNT: u8 = 0b1110;
const PLAYING: u8 = 0x10;
const FLAGS: u8 = ARMED | COUNT | PLAYING;
/// Address changes after the latching read before the write lands (note 12).
const WRITE_DELAY: u8 = 5;
/// Bound for a restored tape position, far past any recording.
const MAX_POSITION: u64 = 1 << 48;

/// RAM bank in the lower window for each control mode, D4–2.
const LOWER: [u8; 8] = [2, 0, 2, 0, 2, 1, 2, 1];
/// RAM bank in the upper window for each mode, or the BIOS.
const UPPER: [Option<u8>; 8] = [None, None, Some(0), Some(2), None, None, Some(1), Some(2)];

impl Latches {
    /// Bounds for a restored Supercharger state. `loads` is the tape's load
    /// count. The caller checks the fields the scheme leaves unused.
    pub(super) fn valid_supercharger(self, loads: u16) -> bool {
        let count = (self.flags & COUNT) >> 1;
        self.rom[1..] == [0, 0]
            && self.flags & !FLAGS == 0
            && (self.flags & ARMED != 0 || count == 0)
            && count < WRITE_DELAY
            && self.last_addr < 0x2000
            && self.seg[0] < loads
            && self.seg[2..] == [0, 0]
            && self.mark < MAX_POSITION
            // A stopped deck holds no anchor tick.
            && (self.flags & PLAYING != 0 || self.stamp == 0)
    }
}

/// Stop the deck at `mark`, leaving the selection at `selected`.
fn stop(latches: &mut Latches, mark: u64, selected: u16) {
    latches.flags &= !PLAYING;
    latches.stamp = 0;
    latches.mark = mark;
    latches.seg[0] = selected;
}

impl Mapper {
    /// A Supercharger with its BIOS and cassette. The RAM starts from the
    /// seeded power-on state.
    ///
    /// # Errors
    /// Refuses a BIOS that is not 2,048 bytes.
    pub fn supercharger(
        tape: Tape,
        bios: Box<[u8]>,
        path: [u8; 4],
        power: PowerOn,
    ) -> Result<Self, MapperError> {
        if bios.len() != BIOS_LEN {
            return Err(MapperError::InvalidImage {
                scheme: Scheme::Ar,
                len: bios.len(),
            });
        }
        let mut mapper = Self {
            scheme: Scheme::Ar,
            outer: Scheme::Ar,
            rom: bios,
            image: None,
            boot_latches: Latches::cold(0),
            cv_ram_image: None,
            ram_banks: 0,
            flash: None,
            mounted: 0,
            latches: Latches::cold(0),
            bus_time: (0, 0),
            ram: Some(MemBlock::new(
                MemId { path, key: 1 },
                MemClass::Volatile,
                RAM_LEN,
            )),
            hotspots: None,
            tape: Some(tape),
            ar_commit: false,
            arm: None,
        };
        mapper.reset(power);
        Ok(mapper)
    }

    /// The cassette of a Supercharger.
    #[must_use]
    pub const fn tape(&self) -> Option<&Tape> {
        self.tape.as_ref()
    }

    fn ar_mode(&self) -> usize {
        usize::from((self.latches.rom[0] >> 2) & 7)
    }

    fn ar_bios_powered(&self) -> bool {
        self.latches.rom[0] & POWER_OFF == 0
    }

    fn ar_pending(&self) -> bool {
        self.latches.flags & ARMED != 0
    }

    fn ar_cancel(&mut self) {
        self.latches.flags &= !(ARMED | COUNT);
    }

    /// Comparator level at the time of the cycle in progress. A deck that is
    /// not playing delivers no signal.
    fn ar_level(&self) -> bool {
        let latches = &self.latches;
        let Some(tape) = self.tape.as_ref().filter(|_| latches.flags & PLAYING != 0) else {
            return false;
        };
        let (now, ticks_per_second) = self.bus_time;
        tape.level(tape.advance(
            latches.mark,
            now.saturating_sub(latches.stamp),
            ticks_per_second,
        ))
    }

    /// The byte a read of `address` returns now, without side effects.
    pub(super) fn ar_value(&self, address: u16, residue: u8) -> u8 {
        let a = usize::from(address & 0x1fff);
        if a & 0x1000 == 0 {
            return residue;
        }
        let mode = self.ar_mode();
        let ram = |bank: u8| {
            self.ram
                .as_ref()
                .map_or(0, |ram| ram.bytes()[usize::from(bank) * BANK + (a & 0x7ff)])
        };
        if a < 0x1800 {
            return ram(LOWER[mode]);
        }
        match UPPER[mode] {
            Some(bank) => ram(bank),
            None if !self.ar_bios_powered() => 0xff,
            None if a == 0x1ff9 => u8::from(self.ar_level()),
            None => self.rom[a & 0x7ff],
        }
    }

    /// Address phase of a cycle: the BIOS handoff cue, the hotspots, the
    /// five-change write transaction and the latch of a read in $1000–10FF.
    pub(super) fn ar_address(&mut self, cycle: Proposal) {
        let a = cycle.pin_address & 0x1fff;
        let read = cycle.direction == Direction::Read;
        let changed = a != self.latches.last_addr;
        self.latches.last_addr = a;
        // The guest hands over to the loader by jumping to $F800.
        if a == 0x1800
            && cycle.kind == AccessKind::Opcode
            && UPPER[self.ar_mode()].is_none()
            && self.ar_bios_powered()
        {
            self.latches.seg[1] = self.latches.seg[1].wrapping_add(1);
        }
        match a {
            // Any access commits the held byte, after the data phase.
            0x1ff8 => {
                self.ar_commit = true;
                self.ar_cancel();
            }
            // With upper RAM mapped $1FF9 is an ordinary RAM read, so it counts
            // as an address change and can land the write (note 12).
            0x1ff9 if read && UPPER[self.ar_mode()].is_none() => self.ar_cancel(),
            _ => {}
        }
        if self.ar_pending() && changed {
            let count = ((self.latches.flags & COUNT) >> 1) + 1;
            if count == WRITE_DELAY {
                self.ar_land(a, read);
            } else {
                self.latches.flags = (self.latches.flags & !COUNT) | (count << 1);
            }
        }
        if read && a & 0x1f00 == 0x1000 {
            let enabled = self.latches.rom[0] & WRITE_ENABLE != 0;
            if !(enabled && self.ar_pending()) {
                self.latches.last_data = a.to_le_bytes()[0];
                if enabled {
                    self.latches.flags |= ARMED;
                }
            }
        }
    }

    /// The pending write reaches its destination: a read of mapped RAM
    /// stores the held byte before the RAM data is returned, anything else
    /// lets the transaction expire.
    fn ar_land(&mut self, address: u16, read: bool) {
        self.ar_cancel();
        if !read || address & 0x1000 == 0 {
            return;
        }
        let mode = self.ar_mode();
        let bank = if address < 0x1800 {
            LOWER[mode]
        } else if let Some(bank) = UPPER[mode] {
            bank
        } else {
            return;
        };
        let offset = usize::from(bank) * BANK + usize::from(address & 0x7ff);
        let held = self.latches.last_data;
        if let Some(ram) = self.ram.as_mut() {
            assert!(ram.set(offset, held));
        }
    }

    /// Data phase of a cycle: a $1FF8 access applies the held byte now that
    /// the old window has answered.
    pub(super) fn ar_data(&mut self, cycle: Proposal) {
        if !core::mem::take(&mut self.ar_commit) {
            return;
        }
        self.latches.rom[0] = self.latches.last_data;
        for window in self.ar_banks().into_iter().flatten() {
            self.log(cycle, window);
        }
    }

    pub(super) fn ar_banks(&self) -> [Option<BankWindow>; 4] {
        let mode = self.ar_mode();
        let upper = match UPPER[mode] {
            Some(bank) => ram_window(0x1800, 0x1fff, bank),
            None => rom_window(0x1800, 0x1fff, 0),
        };
        [
            Some(ram_window(0x1000, 0x17ff, LOWER[mode])),
            Some(upper),
            None,
            None,
        ]
    }

    /// Keep the cassette where it is across a power cycle: the deck is not
    /// part of the console.
    pub(super) fn ar_keep_transport(&mut self, kept: &Latches) {
        let latches = &mut self.latches;
        latches.flags = (latches.flags & !PLAYING) | (kept.flags & PLAYING);
        latches.stamp = kept.stamp;
        latches.mark = kept.mark;
        latches.seg = [kept.seg[0], kept.seg[1], 0, 0];
    }

    /// Whether a deck key with this code and operand is valid on this tape.
    pub(in crate::a2600) fn tape_accepts(&self, code: u8, operand: u8) -> bool {
        let Some(tape) = self.tape.as_ref() else {
            return false;
        };
        match TapeKey::from_code(code, operand) {
            Some(TapeKey::Cue(load)) => usize::from(load) < tape.loads().len(),
            Some(_) => true,
            None => false,
        }
    }

    /// Press a deck key at `at`. Returns false for a key this tape refuses.
    pub(in crate::a2600) fn tape_key(
        &mut self,
        at: u64,
        ticks_per_second: u64,
        key: TapeKey,
    ) -> bool {
        let Some(tape) = self.tape.as_ref() else {
            return false;
        };
        let latches = &mut self.latches;
        let playing = latches.flags & PLAYING != 0;
        let position = if playing {
            tape.advance(
                latches.mark,
                at.saturating_sub(latches.stamp),
                ticks_per_second,
            )
        } else {
            latches.mark
        };
        let selected = latches.seg[0];
        match key {
            TapeKey::Play if !playing => {
                latches.flags |= PLAYING;
                latches.stamp = at;
            }
            TapeKey::Play => {}
            TapeKey::Stop => stop(latches, position, selected),
            TapeKey::Rewind => stop(latches, 0, 0),
            TapeKey::Cue(load) => {
                let Some(start) = tape.loads().get(usize::from(load)).map(|l| l.start) else {
                    return false;
                };
                stop(latches, start, u16::from(load));
            }
        }
        true
    }

    /// The deck at `now`. The loader's requested ID is the board's to add.
    pub(in crate::a2600) fn tape_status(
        &self,
        now: u64,
        ticks_per_second: u64,
    ) -> Option<TapeStatus> {
        let tape = self.tape.as_ref()?;
        let latches = &self.latches;
        let playing = latches.flags & PLAYING != 0;
        Some(TapeStatus {
            loads: tape.loads().len(),
            selected: usize::from(latches.seg[0]),
            playing,
            position: if playing {
                tape.advance(
                    latches.mark,
                    now.saturating_sub(latches.stamp),
                    ticks_per_second,
                )
            } else {
                latches.mark
            },
            length: tape.len(),
            rate: tape.rate(),
            cues: latches.seg[1],
            requested_id: 0,
        })
    }
}
