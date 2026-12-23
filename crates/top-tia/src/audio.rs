// SPDX-License-Identifier: MPL-2.0
//! The two TIA audio channels (crate specification §10).
//!
//! Audio keeps its own modulo-228 colour-clock phase. It never reads the
//! horizontal counter, so RSYNC and WSYNC cannot move it. The board feeds
//! it one call per colour clock, or one call per run of clocks, and both
//! forms give identical state.
//!
//! Per clock, in order: an AUDC/AUDF/AUDV write due now takes effect, each
//! channel's instantaneous amplitude joins its running sum, and then any
//! phase event of this phase fires. A divider phase falls at 9 and 81. An
//! output phase falls at 37 and 149 and first closes the interval with the
//! sample just taken, so the new amplitude is counted before the shift.

use super::view::{ChannelView, SoundView};
use top_state::Pod;

/// Colour clocks per audio period.
pub const PERIOD: u8 = 228;
/// Divider phases, then the output phases that follow them.
const EVENTS: [u8; 4] = [9, 37, 81, 149];
const DIVIDER: [u8; 2] = [EVENTS[0], EVENTS[2]];
const OUTPUT: [u8; 2] = [EVENTS[1], EVENTS[3]];
const AUDC0: u8 = 0x15;
const AUDV1: u8 = 0x1a;

/// Colour clocks between two divider phases on average. Two fall in each
/// 228-clock period, at 72 then 156 clocks apart.
pub const DIVIDER_CLOCKS: u32 = 114;

/// Mean time between rising edges of each AUDC waveform at the output, in
/// 1/128 shifts, for sources that need a nominal pitch (music targets). A
/// shift takes AUDF + 1 divider periods, so a tone of frequency `f` needs
/// `AUDF + 1 = clock / (114 × cycle × f)` with the cycle in whole shifts.
/// Zero means no rising edge (a held level, AUDC 0 and 11).
///
/// Derived from the §10 shift logic, not measured on a console: the gated and
/// polynomial waveforms only have a mean rate, and a tracker note on them is
/// a timbre reference. The values hold for every AUDF, including zero, over
/// one recurrence of the shift state.
pub const MEAN_CYCLE: [u16; 16] = [
    0, 480, 7440, 930, 256, 256, 3968, 496, 511, 496, 3968, 0, 768, 768, 11_904, 1488,
];

/// The mean cycle of `audc` in 1/128 shifts, if it has one.
#[must_use]
pub const fn mean_cycle(audc: u8) -> Option<u16> {
    match MEAN_CYCLE[(audc & 15) as usize] {
        0 => None,
        cycle => Some(cycle),
    }
}

/// Level of the two-channel sum at its maximum (`v` = 30), the reference
/// transfer's full scale.
pub const FULL_SCALE: u16 = 32_767;

/// One channel's registers and its two shift sections. Q is the four-stage
/// output section (output at bit 0). N is the five-stage section. Both shift
/// right and take their new bit at the top.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "held hardware signals between the two phases"
)]
pub struct Channel {
    #[id(1)]
    audc: u8,
    #[id(2)]
    audf: u8,
    #[id(3)]
    audv: u8,
    #[id(4)]
    q: u8,
    #[id(5)]
    n: u8,
    #[id(6)]
    divider: u8,
    /// The divider matched at its last phase, so the next output phase
    /// shifts.
    #[id(7)]
    enable: bool,
    /// The held gate, saved N0 and N input, refreshed at a divider phase.
    #[id(8)]
    gate: bool,
    #[id(9)]
    n0: bool,
    #[id(10)]
    n_input: bool,
    /// Amplitude sum since the last closure.
    #[id(11)]
    sum: u16,
}

impl Channel {
    pub const COLD: Self = Self {
        audc: 0,
        audf: 0,
        audv: 0,
        q: 0xa,
        n: 0,
        divider: 0,
        enable: false,
        gate: true,
        n0: false,
        n_input: false,
        sum: 0,
    };

    const fn amplitude(self) -> u8 {
        if self.q & 1 != 0 { self.audv } else { 0 }
    }

    const fn view(self) -> ChannelView {
        ChannelView {
            control: self.audc,
            frequency: self.audf,
            volume: self.audv,
            divider: self.divider,
            shift4: self.q,
            shift5: self.n,
            armed: self.enable,
            output: self.q & 1 != 0,
        }
    }

    /// The gate for a qualified shift of the four-stage section, by the
    /// low AUDC pair (§10 table, "Gate" column).
    const fn gate_open(audc: u8, n: u8) -> bool {
        match audc & 3 {
            0 | 1 => true,
            2 => n == 2 || n == 3,
            _ => n & 1 != 0,
        }
    }

    /// The next bit for the five-stage section.
    const fn n_input(audc: u8, n: u8, q: u8) -> bool {
        if audc & 3 != 0 {
            n == 0 || (n ^ (n >> 2)) & 1 != 0
        } else {
            audc == 0 || (n == 0 && q == 0) || (q ^ n) & 1 != 0
        }
    }

    /// The bit entering the top of Q on a gated shift.
    const fn q_input(audc: u8, q: u8, n0: bool) -> bool {
        match audc {
            0 => true,
            1..=3 => q == 0 || (q ^ (q >> 1)) & 1 != 0,
            4..=7 => q & 8 == 0,
            8..=11 => n0,
            _ => q & 2 == 0 || q >> 1 == 0b101,
        }
    }

    fn divider_phase(&mut self) {
        if self.enable {
            self.gate = Self::gate_open(self.audc, self.n);
            self.n0 = self.n & 1 != 0;
            self.n_input = Self::n_input(self.audc, self.n, self.q);
        }
        let hit = self.divider == self.audf;
        self.enable = hit;
        self.divider = if hit || self.divider == 31 {
            0
        } else {
            self.divider + 1
        };
    }

    fn output_phase(&mut self) {
        if !self.enable {
            return;
        }
        if self.gate {
            let bit = u8::from(Self::q_input(self.audc, self.q, self.n0));
            self.q = self.q >> 1 | bit << 3;
        }
        self.n = self.n >> 1 | u8::from(self.n_input) << 4;
    }

    const fn valid(self) -> bool {
        self.audc < 16
            && self.audf < 32
            && self.audv < 16
            && self.q < 16
            && self.n < 32
            && self.divider < 32
    }
}

/// A closed averaging interval.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Closure {
    /// Each channel's truncated average amplitude, 0..=15.
    pub stems: [u8; 2],
    /// The mono level of the two stems (§10 reference transfer).
    pub level: u16,
}

/// The reference mono transfer for the sum `v` of two stems (0..=30).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "v is clamped to 30, so the level is at most 32,767"
)]
pub const fn mono_level(v: u8) -> u16 {
    let v = if v > 30 { 30 } else { v } as u32;
    (65_534 * v / (30 + v)) as u16
}

/// Isolated per-channel level of the stereo transfer, for `v` of 0..=15.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "v is clamped to 15, so the level is at most 32,767"
)]
pub const fn stereo_level(v: u8) -> u16 {
    let v = if v > 15 { 15 } else { v } as u32;
    (98_301 * v / (30 + v)) as u16
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Audio {
    #[id(1)]
    channels: [Channel; 2],
    /// Next colour clock's phase, 0..228.
    #[id(2)]
    phase: u8,
    /// Colour clocks summed since the last closure.
    #[id(3)]
    count: u16,
    /// The averages of the last closure.
    #[id(4)]
    stems: [u8; 2],
}

impl Audio {
    pub const COLD: Self = Self {
        channels: [Channel::COLD; 2],
        phase: 0,
        count: 0,
        stems: [0; 2],
    };

    #[must_use]
    pub const fn phase(&self) -> u8 {
        self.phase
    }

    /// The registers and shift sections the debugger shows, copied without
    /// any effect on the chip.
    #[must_use]
    pub const fn view(&self) -> SoundView {
        SoundView {
            channels: [self.channels[0].view(), self.channels[1].view()],
            phase: self.phase,
            stems: self.stems,
        }
    }

    /// The averages of the most recent closure, one per channel.
    #[must_use]
    pub const fn stems(&self) -> [u8; 2] {
        self.stems
    }

    /// The level held between closures.
    #[must_use]
    pub const fn level(&self) -> u16 {
        mono_level(self.stems[0] + self.stems[1])
    }

    /// Number of clock starts before the next level can change.
    #[must_use]
    pub const fn clocks_before_closure(&self) -> u8 {
        match self.phase {
            0..=37 => OUTPUT[0] - self.phase,
            38..=149 => OUTPUT[1] - self.phase,
            _ => PERIOD - self.phase + OUTPUT[0],
        }
    }

    /// The write registers this block decodes.
    #[must_use]
    pub const fn decodes(register: u8) -> bool {
        matches!(register, AUDC0..=AUDV1)
    }

    /// Instantaneous output amplitude of each channel.
    #[must_use]
    pub const fn amplitudes(&self) -> [u8; 2] {
        [self.channels[0].amplitude(), self.channels[1].amplitude()]
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        // A closure leaves count zero at the next phase. Before the first
        // one the sum starts at phase zero, so the phase gives the count.
        let expected = match self.phase {
            0..=37 => [self.phase, self.phase + 78],
            38..=149 => [self.phase - 38; 2],
            p => [p - 150; 2],
        };
        self.phase < PERIOD
            && self.channels.iter().all(|c| c.valid())
            && self.stems.iter().all(|&s| s < 16)
            && expected.contains(&u8::try_from(self.count).unwrap_or(u8::MAX))
            && self.channels.iter().all(|c| c.sum <= 15 * self.count)
    }

    fn write(&mut self, register: u8, data: u8) {
        let channel = &mut self.channels[usize::from((register - AUDC0) & 1)];
        match (register - AUDC0) >> 1 {
            0 => channel.audc = data & 15,
            1 => channel.audf = data & 31,
            _ => channel.audv = data & 15,
        }
    }

    /// Write zero to `AUDC0` through `AUDV1` at once, as a board does for a
    /// loader that silences the chip before it hands over. The mixer's held
    /// level changes at the next closure, as it does for a program's own write.
    pub fn zero_registers(&mut self) {
        for register in AUDC0..=AUDV1 {
            self.write(register, 0);
        }
    }

    fn close(&mut self) -> Closure {
        // Integer average of each channel, truncated separately.
        let count = self.count.max(1);
        self.stems = [0, 1].map(|i| {
            let sum = core::mem::take(&mut self.channels[i].sum);
            u8::try_from(sum / count).unwrap_or(15)
        });
        self.count = 0;
        Closure {
            stems: self.stems,
            level: self.level(),
        }
    }

    /// Advance one colour clock. A write takes effect on this clock.
    pub fn clock(&mut self, write: Option<(u8, u8)>) -> Option<Closure> {
        if let Some((register, data)) = write
            && Self::decodes(register)
        {
            self.write(register, data);
        }
        for channel in &mut self.channels {
            channel.sum += u16::from(channel.amplitude());
        }
        self.count += 1;
        let phase = self.phase;
        self.phase = if phase + 1 == PERIOD { 0 } else { phase + 1 };
        if DIVIDER.contains(&phase) {
            for channel in &mut self.channels {
                channel.divider_phase();
            }
        }
        if OUTPUT.contains(&phase) {
            let closure = self.close();
            for channel in &mut self.channels {
                channel.output_phase();
            }
            return Some(closure);
        }
        None
    }

    /// Advance `count` colour clocks, applying `write` on the first.
    /// `closed` receives the zero-based index of each clock that closed an
    /// interval. The state equals `count` calls to [`Self::clock`], but
    /// the work is one step per phase event instead of one per clock.
    pub fn run(
        &mut self,
        mut count: u64,
        write: Option<(u8, u8)>,
        mut closed: impl FnMut(u64, Closure),
    ) {
        let mut index = 0;
        if count != 0 && write.is_some() {
            if let Some(closure) = self.clock(write) {
                closed(0, closure);
            }
            index = 1;
            count -= 1;
        }
        while count != 0 {
            // Clocks up to and including the next phase event.
            let phase = self.phase;
            let event = EVENTS
                .into_iter()
                .find(|&e| e >= phase)
                .map_or(PERIOD - phase + EVENTS[0], |e| e - phase);
            let quiet = u64::from(event).min(count);
            // Amplitudes are constant until the next event or write.
            for channel in &mut self.channels {
                channel.sum += u16::try_from(quiet).unwrap_or(0) * u16::from(channel.amplitude());
            }
            self.count += u16::try_from(quiet).unwrap_or(0);
            self.phase = u8::try_from((u64::from(phase) + quiet) % u64::from(PERIOD)).unwrap_or(0);
            index += quiet;
            count -= quiet;
            if quiet == u64::from(event) && count != 0 {
                if let Some(closure) = self.clock(None) {
                    closed(index, closure);
                }
                index += 1;
                count -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests;
