// SPDX-License-Identifier: MPL-2.0
//! # Irem M52 sound board
//!
//! ## Used in
//!
//! Moon Patrol, Alpha One, Tropical Angel, Traverse USA and Shot Rider with
//! the small address map. 10-Yard Fight with the large one.
//!
//! ## Overview
//!
//! An MC6803 reads commands from the main board and plays them on two
//! AY-3-8910 and one or two MSM5205. The CPU feeds every ADPCM code itself,
//! paced by VCK on its NMI. Single-source \[1].
//!
//! ## Register / port map
//!
//! ```text
//! small map      large map      access
//! 0000–0fff W    0000–1fff W    ADPCM code: A0 to voice 1, A1 to voice 2
//! 1000–1fff W    2000–3fff W    interrupt acknowledge
//! 2000–7fff R    8000–ffff R    program (small map: A15 is not decoded)
//!
//! P1             data bus of both AY chips
//! P2 bit 0       falling edge writes to the AY
//! P2 bit 1       input, 4.7 kΩ to 5 V
//! P2 bit 2       1 = register number, 0 = data
//! P2 bit 3, 4    select AY 45M, AY 45L
//! AY 45M port A  command latch (input)
//! AY 45M port B  bits 0, 1 reset voices 1, 2. Bits 2–4 S1, S2, 4B of voice 1
//! ```
//!
//! Internal registers and RAM of the CPU cover 0000–001f and 0080–00ff.
//! Single-source \[1].
//!
//! ## Behaviour and quirks
//!
//! 1. **Clocks.** 3.579545 MHz divided by four gives the CPU cycle and the
//!    clock of both AY chips. The MSM5205 run at 384 kHz. Single-source \[1].
//! 2. **Commands.** A command with bit 7 clear asserts IRQ1. An acknowledge
//!    releases it only while the latch has bit 7 set. Reset asserts IRQ1 too.
//!    Single-source \[1].
//! 3. **VCK.** NMI is the inverted VCK of voice 1. Voice 2 is always a slave
//!    of that VCK. Single-source \[1].
//! 4. **AY bus.** The levels before the falling edge select the chip and the
//!    cycle. A chip selected for reading drives P1, 45M first.
//!    Single-source \[1].
//! 5. **Port B at reset.** It is an input and floats high, so both voices are
//!    in reset and wait for an external VCK. No NMI comes until the program
//!    sets the port. Derived from \[1] and the AY data manual (`top-ay`).
//!
//! ## Known unknowns
//!
//! - [U-6590](../../../docs/unknowns/U-6590-msm5205-accumulator.md) — limits of the ADPCM signal.
//! - [U-6591](../../../docs/unknowns/U-6591-irem-sound-analogue.md) — the mixer. The levels
//!   and the two filters here are an approximation.
//!
//! ## References
//!
//! - \[1] MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`,
//!   `src/mame/irem/irem.cpp:84-240,250-376,466-540`.

use top_ay::{AyChip, AySnapshot, AyVariant};
use top_m6801::{Inputs, M6801, Phase, Target, Variant};
use top_msm5205::Msm5205;
use top_state::{Pod, StateError};

/// Output samples per second.
pub const SAMPLE_RATE: u32 = 48_000;
/// Size of the program image. Address 8000 is its first byte.
pub const ROM_SIZE: usize = 0x8000;

/// MSM5205 clocks for each CPU cycle: 384 000 / (3 579 545 / 4).
const MSM_NUM: u32 = 307_200;
const MSM_DEN: u32 = 715_909;
/// MSM5205 clocks for each output sample.
const DIVIDER: u8 = 8;
/// The tone generators change at multiples of this many clocks.
const AY_STEP: u8 = 8;
/// Level of an open port bit.
const OPEN: u8 = 0xff;
/// Strap and idle levels of P2: only P21 has a pull-up.
const PORT2: u8 = 2;
/// Pins of an MSM5205 that takes VCK from outside.
const SLAVE: u8 = 3;

/// Address decoder and number of voices fitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    /// 4 KiB ROMs and one voice.
    Small,
    /// 8 KiB ROMs and two voices.
    Large,
}

/// Saved counts of cycles and ticks stay below this. It is out of reach of a
/// real run, and leaves room to count on.
pub(crate) const MAX_COUNT: u64 = 1 << 62;

/// Q8 levels of the filters.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Filter {
    #[id(1)]
    bass: i32,
    #[id(2)]
    speech: i32,
    #[id(3)]
    dc: i32,
}

impl Filter {
    const RESET: Self = Self {
        bass: 0,
        speech: 0,
        dc: 0,
    };
    const LIMIT: i32 = 1 << 26;

    fn valid(self) -> bool {
        [self.bass, self.speech, self.dc]
            .into_iter()
            .all(|v| (-Self::LIMIT..=Self::LIMIT).contains(&v))
    }

    /// The single voice passes a band of 131 to 723 Hz, as first-order
    /// sections. AC coupling is near 20 Hz.
    fn sample(&mut self, layout: Layout, tone: i32, voices: [i16; 2]) -> i16 {
        let [first, second] = voices.map(i32::from);
        let speech = match layout {
            Layout::Small => {
                // 8 × 1.58 in Q8, for the gain the filter takes away.
                let input = first * 3236;
                self.bass += (input - self.bass) / 59;
                // A loaded state may be at the limits, where 25 times is too
                // much for an i32.
                let step = i64::from(input - self.bass - self.speech) * 25 / 289;
                self.speech += i32::try_from(step).unwrap_or_default();
                self.speech
            }
            Layout::Large => (first + second) * 8 * 256,
        };
        let level = tone * 256 + speech;
        self.dc += (level - self.dc) / 384;
        let out = (level - self.dc) / 256;
        i16::try_from(out.clamp(i16::MIN.into(), i16::MAX.into())).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Registers {
    /// CPU cycles since power on.
    #[id(1)]
    cycles: u64,
    /// Remainder of the MSM5205 clock.
    #[id(2)]
    phase: u32,
    #[id(3)]
    divider: u8,
    #[id(4)]
    latch: u8,
    #[id(5)]
    irq: bool,
    /// AY clocks since its last possible change, and those not yet applied.
    #[id(6)]
    ay_phase: u8,
    #[id(7)]
    pending: u8,
    /// Integral of the AY levels over `span` clocks.
    #[id(8)]
    area: u32,
    #[id(9)]
    span: u8,
    #[id(10)]
    filter: Filter,
}

/// Complete live state. The program is not part of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Snapshot {
    #[id(1)]
    cpu: top_m6801::Snapshot,
    #[id(2)]
    ays: [AySnapshot; 2],
    #[id(3)]
    voices: [Msm5205; 2],
    #[id(4)]
    regs: Registers,
}

#[derive(Clone, Debug)]
pub struct SoundBoard {
    layout: Layout,
    cpu: M6801,
    /// 45M and 45L.
    ays: [AyChip; 2],
    voices: [Msm5205; 2],
    regs: Registers,
}

impl SoundBoard {
    #[must_use]
    pub fn new(layout: Layout) -> Self {
        let mut board = Self {
            layout,
            cpu: M6801::new(Variant::Mc6803),
            ays: [AyChip::cold(AyVariant::Ay38910); 2],
            voices: [Msm5205::new(SLAVE | 4); 2],
            regs: Registers {
                cycles: 0,
                phase: 0,
                divider: 0,
                latch: 0,
                irq: true,
                ay_phase: 0,
                pending: 0,
                area: 0,
                span: 0,
                filter: Filter::RESET,
            },
        };
        board.drive_voices();
        board
    }

    /// Reset line of the board. Oscillator phases, CPU RAM and the analogue
    /// levels remain.
    pub fn reset(&mut self) {
        self.flush();
        // The straps always select the mode of the fitted part.
        let _ = self.cpu.reset(PORT2);
        for ay in &mut self.ays {
            ay.reset_hardware();
        }
        self.regs.ay_phase = 0;
        self.regs.latch = 0;
        self.regs.irq = true;
        self.drive_voices();
    }

    /// Write from the main board.
    pub fn command(&mut self, data: u8) {
        self.regs.latch = data;
        if data & 0x80 == 0 {
            self.regs.irq = true;
        }
    }

    #[must_use]
    pub const fn cpu(&self) -> &M6801 {
        &self.cpu
    }

    /// CPU cycles since power on.
    #[must_use]
    pub const fn cycles(&self) -> u64 {
        self.regs.cycles
    }

    /// Levels of the two voices.
    #[must_use]
    pub fn voices(&self) -> [i16; 2] {
        self.voices.map(|voice| voice.output())
    }

    /// Run whole CPU cycles. `rom` holds [`ROM_SIZE`] bytes, and a missing
    /// byte reads as an empty socket. Each sample comes with the count of
    /// [`Self::cycles`] that completes it.
    pub fn run(&mut self, rom: &[u8], cycles: u32, mut emit: impl FnMut(u64, i16)) {
        for _ in 0..cycles {
            self.cpu_cycle(rom);
            self.regs.cycles += 1;
            self.regs.pending += 1;
            self.regs.ay_phase += 1;
            if self.regs.ay_phase == AY_STEP {
                self.regs.ay_phase = 0;
                self.flush();
            }
            self.regs.phase += MSM_NUM;
            if self.regs.phase >= MSM_DEN {
                self.regs.phase -= MSM_DEN;
                if let Some(sample) = self.voice_clock() {
                    emit(self.regs.cycles, sample);
                }
            }
        }
    }

    fn cpu_cycle(&mut self, rom: &[u8]) {
        let (address, write, target) = self.cpu.bus();
        let mut input = Inputs {
            p2: PORT2,
            irq1_low: self.regs.irq,
            nmi_low: self.voices[0].vck(),
            ..Inputs::default()
        };
        match (target, write) {
            (Target::External, None) => input.p3 = self.fetch(rom, address),
            (Target::Registers, None) if address == 2 => {
                input.p1 = self.ay_bus(self.cpu.signals().p2.resolve(PORT2));
            }
            _ => {}
        }
        // Only these registers can change P20 and the data on P1.
        let ports = target == Target::Registers && address < 4 && write.is_some();
        let before = ports.then(|| self.cpu.signals());
        self.cpu.cycle(&[], input);
        if let Some(before) = before {
            let old = before.p2.resolve(PORT2);
            let new = self.cpu.signals().p2.resolve(PORT2);
            if old & !new & 1 != 0 {
                self.ay_write(old, before.p1.resolve(OPEN));
            }
        }
        if let (Target::External, Some(data)) = (target, write) {
            self.store(address, data);
        }
    }

    fn fetch(&self, rom: &[u8], address: u16) -> u8 {
        let offset = usize::from(address & 0x7fff);
        let selected = match self.layout {
            Layout::Small => offset >= 0x2000,
            Layout::Large => address >= 0x8000,
        };
        if selected {
            rom.get(offset).copied().unwrap_or(OPEN)
        } else {
            OPEN
        }
    }

    fn store(&mut self, address: u16, data: u8) {
        let block = match self.layout {
            Layout::Small => (address & 0x7fff) >> 12,
            Layout::Large => address >> 13,
        };
        match block {
            0 => {
                if address & 1 != 0 {
                    self.voices[0].write(data);
                }
                if address & 2 != 0 && self.layout == Layout::Large {
                    self.voices[1].write(data);
                }
            }
            1 if self.regs.latch & 0x80 != 0 => self.regs.irq = false,
            _ => {}
        }
    }

    fn ay_bus(&self, port2: u8) -> u8 {
        let chip = if port2 & 8 != 0 {
            self.ays[0].read_data_with_ports(self.regs.latch, OPEN)
        } else if port2 & 16 != 0 {
            self.ays[1].read_data_with_ports(OPEN, OPEN)
        } else {
            None
        };
        chip.unwrap_or(OPEN)
    }

    fn ay_write(&mut self, port2: u8, data: u8) {
        self.flush();
        for (ay, select) in self.ays.iter_mut().zip([8, 16]) {
            if port2 & select == 0 {
                continue;
            }
            if port2 & 4 != 0 {
                ay.write_select(data);
            } else {
                ay.write_data(data);
            }
        }
        self.drive_voices();
    }

    /// Put the port B levels of AY 45M on the pins of the voices.
    fn drive_voices(&mut self) {
        let regs = self.ays[0].registers();
        let port = if regs[7] & 0x80 != 0 { regs[15] } else { OPEN };
        self.voices[0].set_pins((port >> 2) & 7);
        self.voices[0].set_reset(port & 1 != 0);
        self.voices[1].set_pins(((port >> 2) & 4) | SLAVE);
        self.voices[1].set_reset(port & 2 != 0);
    }

    /// Bring both AY chips to the present cycle and integrate their levels.
    fn flush(&mut self) {
        let pending = self.regs.pending;
        if pending == 0 {
            return;
        }
        let level = self.ays.iter().map(|ay| ay.output().mix).sum::<u32>();
        self.regs.area += level * u32::from(pending);
        self.regs.span += pending;
        self.regs.pending = 0;
        for ay in &mut self.ays {
            ay.tick_clock(pending.into());
        }
    }

    fn voice_clock(&mut self) -> Option<i16> {
        if self.layout == Layout::Large {
            self.voices[1].clock();
        }
        if let Some(level) = self.voices[0].clock() {
            self.voices[1].set_vck(level);
        }
        self.regs.divider += 1;
        if self.regs.divider < DIVIDER {
            return None;
        }
        self.regs.divider = 0;
        self.flush();
        // The sum of the two chips, each as the mean of its channels.
        let tone = self.regs.area / (u32::from(self.regs.span.max(1)) * 3);
        self.regs.area = 0;
        self.regs.span = 0;
        let tone = i32::try_from(tone).unwrap_or_default();
        let voices = self.voices();
        Some(self.regs.filter.sample(self.layout, tone, voices))
    }

    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            cpu: self.cpu.snapshot(),
            ays: self.ays.each_ref().map(AyChip::snapshot),
            voices: self.voices,
            regs: self.regs,
        }
    }

    /// Build a board from saved state.
    ///
    /// # Errors
    /// Rejects values that the board cannot reach.
    pub fn from_snapshot(layout: Layout, s: &Snapshot) -> Result<Self, StateError> {
        let r = &s.regs;
        let clocks = u128::from(r.cycles) * u128::from(MSM_NUM);
        let den = u128::from(MSM_DEN);
        if r.cycles >= MAX_COUNT
            || clocks % den != u128::from(r.phase)
            || clocks / den % u128::from(DIVIDER) != u128::from(r.divider)
            || r.ay_phase >= AY_STEP
            || r.pending > r.ay_phase
            // A sample lasts at most 19 cycles.
            || u16::from(r.span) + u16::from(r.pending) > 19
            || r.area > u32::from(r.span) * 6 * 32_767
            || (r.latch & 0x80 == 0 && !r.irq)
            || !r.filter.valid()
            || !s.voices.iter().all(Msm5205::valid)
        {
            return Err(StateError::InvalidScalar);
        }
        for ay in &s.ays {
            ay.validate_for(AyVariant::Ay38910)?;
        }
        let [first, second] = &s.ays;
        let mut board = Self {
            layout,
            cpu: M6801::from_snapshot(Variant::Mc6803, &s.cpu)?,
            ays: [
                AyChip::from_snapshot(first)?,
                AyChip::from_snapshot(second)?,
            ],
            voices: s.voices,
            regs: s.regs,
        };
        // The pins must already have the levels of port B.
        board.drive_voices();
        if board.voices != s.voices || board.cpu.signals().phase != Phase::Address {
            return Err(StateError::InvalidScalar);
        }
        Ok(board)
    }
}

#[cfg(test)]
impl Snapshot {
    /// A small board after reset, at a cycle of the sound CPU.
    pub(crate) fn at(cycles: u64) -> Self {
        let mut saved = SoundBoard::new(Layout::Small).snapshot();
        let clocks = u128::from(cycles) * u128::from(MSM_NUM);
        let den = u128::from(MSM_DEN);
        saved.regs.cycles = cycles;
        saved.regs.phase = (clocks % den).try_into().unwrap();
        saved.regs.divider = (clocks / den % u128::from(DIVIDER)).try_into().unwrap();
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::{Filter, Layout, MAX_COUNT, Snapshot, SoundBoard};
    use crate::tests::program;

    #[test]
    fn a_state_at_the_filter_limits_loads_and_runs() {
        let rom = program(0x10);
        for layout in [Layout::Small, Layout::Large] {
            for signs in 0..8 {
                let limit = |bit: i32| Filter::LIMIT * (1 - 2 * ((signs >> bit) & 1));
                let filter = Filter {
                    bass: limit(0),
                    speech: limit(1),
                    dc: limit(2),
                };
                let mut saved = SoundBoard::new(layout).snapshot();
                saved.regs.filter = filter;
                let mut board = SoundBoard::from_snapshot(layout, &saved).unwrap();
                let mut samples = 0;
                board.run(&rom, 2_000, |_, _| samples += 1);
                assert!(samples > 100);
                // It moves towards the signal, so the next save loads too.
                assert!(SoundBoard::from_snapshot(layout, &board.snapshot()).is_ok());
                assert_ne!(board.regs.filter, filter);
            }
        }
    }

    #[test]
    fn a_state_at_the_cycle_limit_is_refused() {
        let rom = program(0x10);
        let at = |cycles| SoundBoard::from_snapshot(Layout::Small, &Snapshot::at(cycles));
        let mut board = at(MAX_COUNT - 1).unwrap();
        board.run(&rom, 2_000, |_, _| {});
        assert_eq!(board.cycles(), MAX_COUNT + 1_999);
        for cycles in [MAX_COUNT, u64::MAX] {
            assert!(at(cycles).is_err());
        }
    }
}
