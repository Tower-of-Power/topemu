// SPDX-License-Identifier: MPL-2.0
//! The YMF278B of a PS3-V1 board, its sample ROM and the output at 48 kHz.
//!
//! # Behaviour and quirks
//! 1. The chip shares the clock of the CPU. It runs when somebody can see
//!    it: at an access, at a rise of its interrupt output and at a cut.
//! 2. An access at a clock follows the events of the chip at that clock. A
//!    cut settles the chip through the last clock before it.
//! 3. The ROM has one fixed bank. Nothing drives the bus past its end, which
//!    reads 0 (model, U-6501).
//! 4. The board has one speaker. It gets the sum of all six halves of the
//!    serial outputs, limited to 16 bits. Single-source \[1]. Both channels
//!    of the host carry it.
//! 5. The speaker holds a frame until the next one, 768 clocks later. An
//!    output sample is the exact mean of the held level over 1/48000 s,
//!    rounded toward zero, and comes out at the end of that time. No DAC or
//!    filter is modelled. Our choice, as on the other boards of this project.
//! 6. An output sample that ends exactly at a cut is still pending.
//! 7. The reset button does not reach the chip (model, U-6503).
//!
//! # Known unknowns
//! U-6522 DAC, speaker wiring and levels.
//!
//! # References
//! - \[1] MAME 0.289, `src/mame/psikyo/psikyosh.cpp:871-876`, by
//!   `docs/research/psikyo-sh2/README.md` §5.
//! - `docs/research/psikyo-sh2/plan.md` §3.

use crate::{Clock, clock::SAMPLE_CLOCKS};
use alloc::vec::Vec;
use top_audio::StereoBox;
use top_state::Stateful;
use top_ymf278b::{State, WaveBus, Ymf278b};

const SAMPLE_RATE: u64 = 48_000;

/// A tick and the output sample that ends in it, left and right.
pub(crate) type Sample = (u64, [i16; 2]);

struct Rom<'a>(&'a [u8]);

impl WaveBus for Rom<'_> {
    fn read(&mut self, address: u32) -> u8 {
        self.0.get(address as usize).copied().unwrap_or(0)
    }
}

/// Time in units that divide both a tick and an output sample.
#[derive(Clone, Copy)]
struct Scale {
    tick: u64,
    sample: u64,
}

impl Scale {
    const fn new(clock: Clock) -> Self {
        let grid = clock.grid().numerator.get();
        let (mut shared, mut rest) = (grid, SAMPLE_RATE);
        while rest != 0 {
            (shared, rest) = (rest, shared % rest);
        }
        Self {
            tick: SAMPLE_RATE / shared,
            sample: grid / shared,
        }
    }
}

pub(crate) struct Sound {
    chip: Ymf278b,
    clock: Clock,
    scale: Scale,
    speaker: StereoBox,
    /// Clock of the next rise of the interrupt output. It follows from the
    /// chip.
    irq_at: u64,
    samples: Vec<Sample>,
}

impl Sound {
    pub(crate) fn new(clock: Clock) -> Self {
        Self {
            chip: Ymf278b::new(),
            clock,
            scale: Scale::new(clock),
            speaker: StereoBox::default(),
            irq_at: u64::MAX,
            samples: Vec::new(),
        }
    }

    pub(crate) const fn chip(&self) -> &Ymf278b {
        &self.chip
    }

    pub(crate) fn irq(&self) -> bool {
        self.chip.irq()
    }

    pub(crate) const fn irq_at(&self) -> u64 {
        self.irq_at
    }

    /// Samples that ended since the last call of `clear`.
    pub(crate) fn samples(&self) -> &[Sample] {
        &self.samples
    }

    pub(crate) fn clear(&mut self) {
        self.samples.clear();
    }

    /// Settle the chip through a clock, that clock included.
    pub(crate) fn run(&mut self, clock: u64, rom: &[u8]) {
        let mut edge = self.chip.next_frame();
        let Self {
            chip,
            clock: grid,
            scale,
            speaker,
            samples,
            ..
        } = self;
        chip.run_until(clock, &mut Rom(rom), |frame| {
            advance(speaker, *scale, grid.tick_of_clock(edge), samples);
            let level = frame.mono().clamp(i16::MIN.into(), i16::MAX.into());
            // The level fits after the limit.
            speaker.hold([i16::try_from(level).unwrap_or(0); 2]);
            edge += SAMPLE_CLOCKS;
        });
        self.plan();
    }

    /// Settle everything before a tick.
    pub(crate) fn cut(&mut self, tick: u64, rom: &[u8]) {
        if let Some(last) = self.clock.clock_before(tick) {
            self.run(last, rom);
        }
        advance(&mut self.speaker, self.scale, tick, &mut self.samples);
    }

    pub(crate) fn read(&mut self, clock: u64, port: u8, rom: &[u8]) -> u8 {
        self.run(clock, rom);
        self.chip.read(port, &mut Rom(rom))
    }

    pub(crate) fn write(&mut self, clock: u64, port: u8, data: u8, rom: &[u8]) {
        self.run(clock, rom);
        self.chip.write(port, data, &mut Rom(rom));
        self.plan();
    }

    fn plan(&mut self) {
        self.irq_at = self.chip.next_irq().unwrap_or(u64::MAX);
    }

    pub(crate) fn save(&self) -> (State, StereoBox) {
        let mut chip = State::reset(0);
        self.chip.save_scalars(&mut chip);
        (chip, self.speaker)
    }

    pub(crate) fn load(&mut self, chip: &State, speaker: StereoBox) {
        self.chip.load_scalars(chip);
        self.speaker = speaker;
        self.samples.clear();
        self.plan();
    }

    /// Whether a chip and a speaker can be like this at a cut, with the
    /// interrupt output at `irq`. It also leaves room for every later sum.
    pub(crate) fn valid(
        chip: &State,
        speaker: StereoBox,
        clock: Clock,
        tick: u64,
        irq: bool,
    ) -> bool {
        let scale = Scale::new(clock);
        let Some(at) = tick.checked_mul(scale.tick).filter(|&at| at < 1 << 62) else {
            return false;
        };
        let mut sound = Self::new(clock);
        sound.chip.load_scalars(chip);
        chip.valid()
            && sound.chip.now() == clock.clock_before(tick).unwrap_or(0)
            && sound.irq() == irq
            && speaker.valid_at(at, scale.sample)
    }
}

/// Hold the level of the speaker up to a tick.
fn advance(speaker: &mut StereoBox, scale: Scale, tick: u64, samples: &mut Vec<Sample>) {
    let end = tick * scale.tick;
    loop {
        let edge = speaker.deadline(scale.sample);
        if edge >= end {
            break;
        }
        speaker.advance(edge);
        let (_, sample) = speaker.close(scale.sample);
        samples.push((edge / scale.tick, sample));
    }
    speaker.advance(end);
}
