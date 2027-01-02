// SPDX-License-Identifier: MPL-2.0
//! The YMF278B of a board, its sample ROM and the output at 48 kHz.
//!
//! # Memory map
//! The 4 MiB of the chip are four windows of 1 MiB. On PS4 each one shows a
//! page of the sample ROMs that the CPU selects. At power-on window n shows
//! page n. The other boards have no selectors and show the same. A page that
//! is not fitted cannot be selected. Single-source \[2].
//!
//! # Behaviour and quirks
//! 1. The chip shares the clock of the CPU. It runs when somebody can see
//!    it: at an access, at a rise of its interrupt output and at a cut.
//! 2. An access at a clock follows the events of the chip at that clock. A
//!    cut settles the chip through the last clock before it.
//! 3. Nothing drives the bus past the end of the ROM, which reads 0 (model,
//!    U-6501).
//! 4. PS3 and PS5 boards have one speaker. It gets the sum of all six halves
//!    of the serial outputs, limited to 16 bits. Single-source \[1]. Both
//!    channels of the host carry it. PS4 has a speaker for each screen: the
//!    sum of the right halves goes to the left one, head 0, and the sum of
//!    the left halves to the right one. Single-source \[2].
//! 5. The speaker holds a frame until the next one, 768 clocks later. An
//!    output sample is the exact mean of the held level over 1/48000 s,
//!    rounded toward zero, and comes out at the end of that time. No DAC or
//!    filter is modelled. Our choice, as on the other boards of this project.
//! 6. An output sample that ends exactly at a cut is still pending.
//! 7. The reset button does not reach the chip (model, U-6503).
//! 8. A voice that plays reads the page that its window shows at that time.
//!
//! # Known unknowns
//! U-6522 DAC, speaker wiring and levels. U-6523 sample pages of PS4.
//!
//! # References
//! - \[1] MAME 0.289, `src/mame/psikyo/psikyosh.cpp:871-876`, by
//!   `docs/research/psikyo-sh2/README.md` §5.
//! - \[2] MAME 0.289, `src/mame/psikyo/psikyo4.cpp:244-260,293-299,
//!   505-512,559-571`, by the same study, §§2, 5.
//! - `docs/research/psikyo-sh2/plan.md` §3.

use crate::{Clock, clock::SAMPLE_CLOCKS};
use alloc::vec::Vec;
use top_audio::StereoBox;
use top_state::Stateful;
use top_ymf278b::{State, WaveBus, Ymf278b};

const SAMPLE_RATE: u64 = 48_000;

/// A tick and the output sample that ends in it, left and right.
pub(crate) type Sample = (u64, [i16; 2]);

/// Page of each window from the power-on of a PS4, and always on the others.
pub(crate) const PAGES: [u8; 4] = [0, 1, 2, 3];

/// The sample ROMs as the chip sees them.
#[derive(Clone, Copy)]
pub(crate) struct Rom<'a> {
    bytes: &'a [u8],
    pages: [u8; 4],
}

impl<'a> Rom<'a> {
    pub(crate) const fn new(bytes: &'a [u8], pages: [u8; 4]) -> Self {
        Self { bytes, pages }
    }
}

impl WaveBus for Rom<'_> {
    fn read(&mut self, address: u32) -> u8 {
        let page = usize::from(self.pages[(address >> 20 & 3) as usize]);
        let index = page << 20 | (address & 0xf_ffff) as usize;
        self.bytes.get(index).copied().unwrap_or(0)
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
    /// Each screen has a speaker.
    split: bool,
    speaker: StereoBox,
    /// Clock of the next rise of the interrupt output. It follows from the
    /// chip.
    irq_at: u64,
    samples: Vec<Sample>,
}

impl Sound {
    pub(crate) fn new(clock: Clock, split: bool) -> Self {
        Self {
            chip: Ymf278b::new(),
            clock,
            scale: Scale::new(clock),
            split,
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
    pub(crate) fn run(&mut self, clock: u64, mut rom: Rom) {
        let mut edge = self.chip.next_frame();
        let Self {
            chip,
            clock: grid,
            scale,
            split,
            speaker,
            samples,
            ..
        } = self;
        chip.run_until(clock, &mut rom, |frame| {
            advance(speaker, *scale, grid.tick_of_clock(edge), samples);
            let [left, right] = frame.sides();
            speaker.hold(if *split {
                [limit(right), limit(left)]
            } else {
                [limit(left + right); 2]
            });
            edge += SAMPLE_CLOCKS;
        });
        self.plan();
    }

    /// Settle everything before a tick.
    pub(crate) fn cut(&mut self, tick: u64, rom: Rom) {
        if let Some(last) = self.clock.clock_before(tick) {
            self.run(last, rom);
        }
        advance(&mut self.speaker, self.scale, tick, &mut self.samples);
    }

    pub(crate) fn read(&mut self, clock: u64, port: u8, mut rom: Rom) -> u8 {
        self.run(clock, rom);
        self.chip.read(port, &mut rom)
    }

    pub(crate) fn write(&mut self, clock: u64, port: u8, data: u8, mut rom: Rom) {
        self.run(clock, rom);
        self.chip.write(port, data, &mut rom);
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
        let mut sound = Self::new(clock, false);
        sound.chip.load_scalars(chip);
        chip.valid()
            && sound.chip.now() == clock.clock_before(tick).unwrap_or(0)
            && sound.irq() == irq
            && speaker.valid_at(at, scale.sample)
    }
}

/// A sum as the converter takes it.
fn limit(sum: i32) -> i16 {
    i16::try_from(sum.clamp(i16::MIN.into(), i16::MAX.into())).unwrap_or(0)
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
