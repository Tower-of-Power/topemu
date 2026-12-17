// SPDX-License-Identifier: MPL-2.0
//! The DPC display processor on Pitfall II's board (cartridge specification
//! notes 10 and 11, with the readings of note 19).

use top_6502::{Direction, Proposal};
use top_state::Pod;

use super::{Mapper, Scheme};

/// Two 4 KiB program banks, then the 2 KiB display ROM. A trailing 0–256 bytes
/// of the dump are not part of the board.
pub(super) const IMAGE_LEN: usize = 10_240;
const DISPLAY_START: usize = 8192;
/// The music oscillator of the Stella profile (note 11, U-1438).
const OSC_HZ: u64 = 20_000;
/// Largest `ticks_per_second` of any video standard; bounds the oscillator
/// remainder of a restored state.
const MAX_TICKS_PER_SECOND: u64 = 161_079_525;
/// Amplitude weight of music fetchers 5, 6 and 7.
const MUSIC_WEIGHT: [u8; 3] = [4, 5, 6];
const COUNTER_MASK: u16 = 0x07ff;

/// Fetcher, music and random-number state of the cartridge chip.
#[derive(Clone, Copy, Pod)]
pub(in crate::a2600::cart) struct Dpc {
    #[id(1)]
    pub(in crate::a2600::cart) top: [u8; 8],
    #[id(2)]
    pub(in crate::a2600::cart) bottom: [u8; 8],
    /// 11-bit down-counters.
    #[id(3)]
    pub(in crate::a2600::cart) counter: [u16; 8],
    /// Bit i is fetcher i's flag.
    #[id(4)]
    pub(in crate::a2600::cart) flags: u8,
    /// Bit i is music mode on fetcher i, for 5–7 only.
    #[id(5)]
    pub(in crate::a2600::cart) music: u8,
    #[id(6)]
    pub(in crate::a2600::cart) rng: u8,
    /// Emulated time of the last oscillator update.
    #[id(7)]
    pub(in crate::a2600::cart) at: u64,
    /// Oscillator remainder, in ticks times oscillator Hz below one clock.
    #[id(8)]
    pub(in crate::a2600::cart) phase: u64,
}

impl Dpc {
    /// Every other board carries this, all zero.
    pub(in crate::a2600::cart) const ABSENT: Self = Self {
        top: [0; 8],
        bottom: [0; 8],
        counter: [0; 8],
        flags: 0,
        music: 0,
        rng: 0,
        at: 0,
        phase: 0,
    };

    /// Power-on state: fetchers and flags zero, music off, random seed 1.
    pub(in crate::a2600::cart) const COLD: Self = Self {
        rng: 1,
        ..Self::ABSENT
    };

    /// Bounds for a restored state, on a DPC board or any other.
    pub(in crate::a2600::cart) fn valid(self, board: bool) -> bool {
        if !board {
            return self.top == [0; 8]
                && self.bottom == [0; 8]
                && self.counter == [0; 8]
                && self.flags == 0
                && self.music == 0
                && self.rng == 0
                && self.at == 0
                && self.phase == 0;
        }
        self.counter.iter().all(|&c| c <= COUNTER_MASK)
            && self.music & !0xe0 == 0
            && self.phase < MAX_TICKS_PER_SECOND
    }

    const fn music_on(self, fetcher: usize) -> bool {
        self.music & (1 << fetcher) != 0
    }

    const fn flag(self, fetcher: usize) -> bool {
        self.flags & (1 << fetcher) != 0
    }

    fn set_flag(&mut self, fetcher: usize, on: bool) {
        self.flags = (self.flags & !(1 << fetcher)) | (u8::from(on) << fetcher);
    }

    /// The generator advances on every clock: the complement of the XOR of
    /// bits 7, 5, 4 and 3 enters bit 0 (note 10).
    fn clock_rng(&mut self) {
        let r = self.rng;
        let feedback = (((r >> 7) ^ (r >> 5) ^ (r >> 4) ^ (r >> 3)) & 1) ^ 1;
        self.rng = (r << 1) | feedback;
    }

    /// Four-bit DAC level of the enabled, gated music fetchers.
    fn level(self) -> u8 {
        let mut sum = 0;
        for (weight, fetcher) in MUSIC_WEIGHT.into_iter().zip(5..) {
            if self.music_on(fetcher) && self.flag(fetcher) {
                sum += weight;
            }
        }
        sum
    }

    /// Run `clocks` oscillator clocks on every enabled music fetcher and
    /// recompute its gate from the new low count.
    fn oscillate(&mut self, clocks: u64) {
        for fetcher in 5..8 {
            if !self.music_on(fetcher) {
                continue;
            }
            let counter = self.counter[fetcher];
            let top = self.top[fetcher];
            let low = wrap_down(counter.to_le_bytes()[0], top, clocks);
            self.counter[fetcher] = (counter & 0x0700) | u16::from(low);
            self.set_flag(fetcher, low > self.bottom[fetcher] && low <= top);
        }
    }
}

/// Count `clocks` steps down through `top`..=0, wrapping from 0 back to `top`.
/// A top of zero holds zero. A start above `top` first runs down to zero.
fn wrap_down(low: u8, top: u8, clocks: u64) -> u8 {
    if top == 0 {
        return 0;
    }
    let low = u64::from(low);
    if clocks <= low {
        return u8::try_from(low - clocks).expect("below a byte");
    }
    let after_wrap = clocks - low - 1;
    u8::try_from(u64::from(top) - after_wrap % (u64::from(top) + 1)).expect("at most top")
}

impl Mapper {
    /// Normalized image: the two program banks and the display ROM.
    pub(super) fn dpc_image(rom: &[u8]) -> alloc::boxed::Box<[u8]> {
        rom[..IMAGE_LEN].into()
    }

    /// Remember the time of the bus cycle about to run, for the oscillator.
    pub(super) fn dpc_time(&mut self, at: u64, ticks_per_second: u64) {
        self.bus_time = (at, ticks_per_second);
    }

    /// Clock the random-number generator, as every cartridge access does.
    fn dpc_clock_rng(&mut self) {
        self.latches.dpc.clock_rng();
    }

    /// Advance the music oscillator to the current cycle (note 11).
    fn dpc_run_oscillator(&mut self) {
        let (now, ticks_per_second) = self.bus_time;
        let dpc = &mut self.latches.dpc;
        if ticks_per_second == 0 {
            return;
        }
        let elapsed = now.saturating_sub(dpc.at);
        dpc.at = now.max(dpc.at);
        let total = u128::from(dpc.phase) + u128::from(elapsed) * u128::from(OSC_HZ);
        let rate = u128::from(ticks_per_second);
        // The quotient fits: elapsed is below 2^64 and OSC_HZ below 2^15.
        let clocks = u64::try_from(total / rate).unwrap_or(u64::MAX);
        dpc.phase = u64::try_from(total % rate).expect("below the tick rate");
        dpc.oscillate(clocks);
    }

    /// Register and ROM data at `address` as a read now would return it,
    /// without side effects.
    pub(super) fn dpc_value(&self, address: u16, residue: u8) -> u8 {
        let a = address & 0x1fff;
        if a >= 0x1080 {
            return self.rom[self.rom_offset(a)];
        }
        let dpc = self.latches.dpc;
        let i = usize::from(a & 7);
        let flag = if dpc.flag(i) { 0xff } else { 0 };
        let display = || self.rom[DISPLAY_START + usize::from(COUNTER_MASK - dpc.counter[i])];
        match (a & 0x7f) >> 3 {
            0 if i < 4 => dpc.rng,
            0 => dpc.level(),
            1 => display(),
            2 => display() & flag,
            3..=6 => 0,
            7 => flag,
            _ => residue,
        }
    }

    /// A read with A12 high: the data and its side effects.
    pub(super) fn dpc_read(&mut self, address: u16, residue: u8) -> u8 {
        let a = address & 0x1fff;
        if !(0x1080..0x1fc0).contains(&a) {
            self.dpc_clock_rng();
        }
        let i = usize::from(a & 7);
        if a < 0x1040 {
            match (a & 0x7f) >> 3 {
                0 if i >= 4 => self.dpc_run_oscillator(),
                1..=7 => {
                    // Flag update from the pre-decrement low byte; top wins.
                    let dpc = &mut self.latches.dpc;
                    let low = dpc.counter[i].to_le_bytes()[0];
                    if low == dpc.top[i] {
                        dpc.set_flag(i, true);
                    } else if low == dpc.bottom[i] {
                        dpc.set_flag(i, false);
                    }
                }
                _ => {}
            }
        }
        let byte = self.dpc_value(a, residue);
        if (0x1008..0x1040).contains(&a) {
            let dpc = &mut self.latches.dpc;
            if !dpc.music_on(i) {
                dpc.counter[i] = dpc.counter[i].wrapping_sub(1) & COUNTER_MASK;
            }
        }
        byte
    }

    /// Cycle data hook: a write with A12 high clocks the generator and may
    /// load a fetcher register or reseed the generator.
    pub(super) fn dpc_write(&mut self, cycle: Proposal, byte: u8) {
        let a = cycle.pin_address & 0x1fff;
        if a & 0x1000 == 0 || !matches!(cycle.direction, Direction::Write(_)) {
            return;
        }
        self.dpc_clock_rng();
        if !(0x1040..0x1080).contains(&a) {
            return;
        }
        let i = usize::from(a & 7);
        let dpc = &mut self.latches.dpc;
        match (a & 0x78) >> 3 {
            8 => {
                dpc.top[i] = byte;
                dpc.set_flag(i, false);
            }
            9 => dpc.bottom[i] = byte,
            0xa => {
                // In music mode a low-count write selects the top value.
                let low = if dpc.music_on(i) { dpc.top[i] } else { byte };
                dpc.counter[i] = (dpc.counter[i] & 0x0700) | u16::from(low);
            }
            0xb => {
                dpc.counter[i] = (dpc.counter[i] & 0x00ff) | (u16::from(byte & 7) << 8);
                if i >= 5 {
                    dpc.music = (dpc.music & !(1 << i)) | (u8::from(byte & 0x10 != 0) << i);
                }
            }
            0xe => dpc.rng = 1,
            _ => {}
        }
    }

    /// The four-bit music level the board currently presents, for a debugger
    /// audio stem. `None` on other boards. The sound reaches the mixer through
    /// the TIA volume register, which the guest writes from this level.
    #[must_use]
    pub fn dpc_music_level(&self) -> Option<u8> {
        (self.scheme == Scheme::Dpc).then(|| self.latches.dpc.level())
    }
}
