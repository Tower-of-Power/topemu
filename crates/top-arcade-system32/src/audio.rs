// SPDX-License-Identifier: MPL-2.0
//! Z80, YM3438 pair and RAM PCM (5C105 / 315-5476A).
//!
//! ## Used in
//! Single-screen System 32 stereo sound section.
//!
//! ## Overview
//! Six /4 clocks retire one FM slot. The RF5C68 interface fetches one
//! stereo frame per 384 clocks of the 12.5 MHz input \[1]\[2]. The model
//! averages the two FM pin streams over each output interval, adds held
//! PCM and saturates to signed 16-bit. No cabinet filter is assumed.
//!
//! ## Register / port map
//! ```text
//! 0000..9fff fixed   a000..bfff 8 KiB bank   c000..cfff PCM 0..8
//! d000..dfff wave    e000..ffff shared
//! 80/90 FM A/B       a0/b0 bank low/high     c0 clear/reply
//! d0..d2 sources     d3 mask (aliases d4..d7)
//! ```
//!
//! ## Behaviour and quirks
//! 1. B0 data bits 2,0,1 drive page bits 6,7,8. A write to C5 can
//!    acknowledge sound and signal main in one strobe \[1].
//! 2. Only FM A drives source zero. Main drives source one. All selected
//!    slots latch, and IM 2 sees twice the first eligible slot \[1].
//! 3. Direct wave reads work during playback. A loop marker fetches its
//!    target in the same frame \[2]. No extra F1 echo is assigned.
//!
//! ## Known unknowns
//! - U-5740 covers part identification, IRQ routing, gains and F1 reads.
//!
//! ## References
//! - \[1] Single-source, docs/research/system32/README.md:456-510,
//!   MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/segas32.cpp:914-1022,1220-1272,2267-2270.
//! - \[2] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/devices/sound/rf5c68.cpp:136-188,215-269,279-292,
//!   crates/top-audio/src/rf5c68.rs:22-46,140-163 and
//!   crates/top-opn2/src/lib.rs:497-537,635-664.

use crate::{AUDIO_HZ, Event, MASTER_HZ, Regions, state::ram};
use top_audio::rf5c68::{Rf5c68, WAVE_BYTES, WAVE_FILL};
use top_bus::{AsyncIn, CycleKind, Transaction};
use top_opn2::{Config, Opn2, SLOT_TICKS};
use top_state::{MemBlock, Pod};

#[derive(Clone, Copy, Pod)]
pub(super) struct Registers {
    #[id(1)]
    pub bus: Transaction,
    #[id(2)]
    pub reset: AsyncIn,
    #[id(3)]
    bank: u16,
    #[id(4)]
    slots: [u8; 3],
    #[id(5)]
    mask: u8,
    #[id(6)]
    pending: u8,
    #[id(7)]
    chip: Rf5c68,
    #[id(8)]
    held: [i16; 2],
    #[id(9)]
    sum: [i32; 2],
    #[id(10)]
    count: u8,
    #[id(11)]
    pub reset_at: u64,
}

impl Registers {
    fn new(tick: u64) -> Self {
        Self {
            bus: Transaction::default(),
            reset: AsyncIn {
                level: 1,
                edge_id: 1,
                since: tick / 4,
                released: None,
            },
            bank: 0,
            slots: [0xff; 3],
            mask: 0xff,
            pending: 0,
            chip: Rf5c68::RESET,
            held: [0; 2],
            sum: [0; 2],
            count: 0,
            reset_at: tick,
        }
    }

    pub fn reset_line(&mut self, asserted: bool, at: u64) {
        if asserted == (self.reset.level != 0) {
            return;
        }
        self.reset.level = u8::from(asserted);
        if asserted {
            self.reset.edge_id += 1;
            self.reset.since = at;
            self.reset.released = None;
        } else {
            self.reset.released = Some(at);
        }
    }

    pub fn signal(&mut self, source: u8, high: bool) {
        for (i, &route) in self.slots.iter().enumerate() {
            if route == source {
                self.pending = (self.pending & !(1 << i)) | (u8::from(high) << i);
            }
        }
    }

    pub fn vector(&self) -> Option<u8> {
        let active = self.pending & !self.mask;
        (active != 0).then(|| active.trailing_zeros().to_le_bytes()[0] * 2)
    }

    pub fn valid(&self, tick: u64, released: bool) -> bool {
        let edge = tick / 4;
        let pin = self.reset;
        // FM slots on an exact output boundary contribute to that sample.
        let output = u128::from(tick) * u128::from(AUDIO_HZ) / u128::from(MASTER_HZ);
        let mixed = output * u128::from(MASTER_HZ) / (24 * u128::from(AUDIO_HZ));
        let start = mixed.max(u128::from(self.reset_at / 24));
        self.reset_at <= tick
            && pin.level == u8::from(!released)
            && (1..=edge + 1).contains(&pin.edge_id)
            && (self.reset_at / 4..=edge).contains(&pin.since)
            && pin.released.is_some() == released
            && pin
                .released
                .is_none_or(|at| (pin.since..=edge).contains(&at))
            && self.bank <= 511
            && self.pending <= 7
            && self.chip.valid()
            && start + u128::from(self.count) == u128::from(tick / 24)
            && self
                .sum
                .iter()
                .all(|v| v.unsigned_abs() <= u32::from(self.count) * 65536)
    }
}

pub(super) struct Sound {
    pub regs: Registers,
    pub wave: MemBlock,
    pub fm: [Opn2; 2],
    /// FM slots retired since power-on.
    slot: u64,
    /// First slot that can change the interrupt of FM A.
    pub due: u64,
}

impl Sound {
    pub fn new() -> Self {
        let mut wave = ram(4, 1, WAVE_BYTES);
        assert!(wave.fill(0, WAVE_BYTES, WAVE_FILL));
        Self {
            regs: Registers::new(0),
            wave,
            fm: core::array::from_fn(|_| Opn2::new(Config::YM3438)),
            slot: 0,
            due: 0,
        }
    }

    pub fn reset(&mut self, tick: u64) {
        self.regs = Registers::new(tick);
        for chip in &mut self.fm {
            chip.reset();
        }
    }

    /// The chips have retired `slot` slots.
    pub fn stand_at(&mut self, slot: u64) {
        self.slot = slot;
        self.look();
    }

    /// Find the next slot that can change the interrupt of FM A.
    fn look(&mut self) {
        let quiet = self.fm[0].quiet_irq_slots();
        self.due = self.slot.saturating_add(quiet).saturating_add(1);
    }

    /// Retire the FM slots up to `slot`, if any is left. They must not pass
    /// `due`, so that only the last one can change the interrupt.
    pub fn follow(&mut self, slot: u64, emit: &mut impl FnMut(Event)) {
        let count = slot.saturating_sub(self.slot);
        if count == 0 {
            return;
        }
        debug_assert!(slot <= self.due);
        self.slot = slot;
        let irq = self.fm[0].irq();
        for (index, chip) in (0_u8..).zip(&mut self.fm) {
            chip.advance(count * u64::from(SLOT_TICKS), |pins| {
                for (sum, pin) in self.regs.sum.iter_mut().zip(pins) {
                    *sum += i32::from(pin);
                }
                emit(Event::Fm(index, pins));
            });
        }
        self.regs.count += count.to_le_bytes()[0];
        if irq != self.fm[0].irq() {
            self.regs.signal(0, !irq);
        }
        if slot >= self.due {
            self.look();
        }
    }

    /// The last status read of this chip was at `slot`. The chip may stand at
    /// a later slot only if [`Self::still`] says that it kept the byte.
    pub fn stamp(&mut self, index: usize, slot: u64) {
        self.fm[index].stamp_status_read(self.slot.saturating_sub(slot));
    }

    /// First tick at which a program could see a change, if it only polls
    /// the chips whose last status byte is given and takes the interrupt of
    /// FM A. `None` if a chip cannot tell or has a new byte already.
    pub fn still(&self, seen: [Option<u8>; 2]) -> Option<u64> {
        let mut due = self.due;
        for (chip, seen) in self.fm.iter().zip(seen) {
            let Some(seen) = seen else { continue };
            let (status, quiet) = chip.still_status()?;
            if status != seen {
                return None;
            }
            due = due.min(self.slot.saturating_add(quiet).saturating_add(1));
        }
        // No tick comes near the end of the count, see `MAX_TICK`.
        Some(due.saturating_mul(24).min(u64::MAX / 2))
    }

    pub fn pcm(&mut self, emit: &mut impl FnMut(Event)) {
        self.regs.held = self.regs.chip.frame(self.wave.bytes(), |_| {});
        emit(Event::Pcm(self.regs.held));
    }

    pub fn sample(&mut self) -> [i16; 2] {
        let count = i32::from(core::mem::take(&mut self.regs.count).max(1));
        let sum = core::mem::take(&mut self.regs.sum);
        core::array::from_fn(|i| {
            let level = sum[i] / count + i32::from(self.regs.held[i]);
            i16::try_from(level.clamp(-32768, 32767)).unwrap_or_default()
        })
    }

    fn port(&mut self, port: u8, value: u8, main: &mut u8) {
        let regs = &mut self.regs;
        match port {
            0x80..=0x9f => {
                self.fm[usize::from(port >> 4 & 1)].write(port & 3, value);
                self.look();
            }
            0xa0..=0xaf => regs.bank = (regs.bank & 0x1c0) | u16::from(value & 63),
            0xb0..=0xbf => {
                regs.bank =
                    (regs.bank & 63) | (u16::from(value & 4) << 4) | (u16::from(value & 3) << 7);
            }
            0xc0..=0xcf => {
                if port & 1 != 0 {
                    regs.pending &= value;
                }
                if port & 4 != 0 {
                    *main |= 4;
                }
            }
            0xd0..=0xd7 if port & 3 == 3 => regs.mask = value,
            0xd0..=0xd7 => regs.slots[usize::from(port & 3)] = value,
            _ => {}
        }
    }

    /// The caller has retired the FM slots before an access to their ports.
    pub fn access(
        &mut self,
        rom: &Regions,
        shared: &mut MemBlock,
        main: &mut u8,
        kind: CycleKind,
        address: u16,
        data: u8,
    ) -> u8 {
        let addr = usize::from(address);
        let port = address.to_le_bytes()[0];
        match kind {
            CycleKind::Iack => self.regs.vector().unwrap_or(0xff),
            CycleKind::IoRead if (0x80..=0x9f).contains(&port) => {
                self.fm[usize::from(port >> 4 & 1)].read(port & 3)
            }
            CycleKind::IoRead => 0xff,
            CycleKind::IoWrite => {
                self.port(port, data, main);
                data
            }
            CycleKind::Write => {
                match addr {
                    0xc000..=0xcfff if port & 15 <= 8 => {
                        self.regs.chip.write_register(port & 15, data);
                    }
                    0xd000..=0xdfff => assert!(self.wave.set(self.regs.chip.window(address), data)),
                    0xe000.. => assert!(shared.set(addr & 8191, data)),
                    _ => {}
                }
                data
            }
            _ => match addr {
                0..=0x9fff => rom.audio[addr],
                0xa000..=0xbfff => rom.audio[usize::from(self.regs.bank) * 8192 + (addr & 8191)],
                0xc000..=0xcfff => 0xff,
                0xd000..=0xdfff => self.wave.bytes()[self.regs.chip.window(address)],
                _ => shared.bytes()[addr & 8191],
            },
        }
    }
}
