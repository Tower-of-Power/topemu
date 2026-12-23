// SPDX-License-Identifier: MPL-2.0
//! Board audio wiring. ADR-0019 tie steps 5 and 6, SND1 `T6W28` and board mixer specs.
//!
//! The TLCS and the Z80 write the same two PSG ports. A write names its
//! effect tick. The mixer completes every visit and output deadline through
//! that tick first, then applies the byte. Steps run in increasing tick order
//! and the Z80 effects follow the main effects inside one tick, so a
//! simultaneous Z80 write lands last on the common selector (tie step 5).
//!
//! Implementation notes. The spec is silent on three points, recorded in U-1348
//! and U-1350. The host Reset input and a Z80 restart leave the chip, the source
//! selector and the DAC holds alone. Reads of `$A0..$A3` and `$B8` return `$00`.
//! A word store to `$A2` is two byte beats, so the two holds change on two ticks.
//! Every run cut ends in `advance(cut)`. A pair deadline at the cut stays pending
//! and `[0, T)` holds `ceil(T / 256)` pairs. Pairs reach the host through
//! `NgpExt::run_ngp_with_audio`.
use crate::profile::{Hooks, Stage};
use alloc::vec::Vec;
use top_audio::ngp::{Brackets, NgpMixer};
use top_bus::av::{AudioSink, PcmBatch};
use top_psg::t6w28::{Port, T6w28};

/// Indexed pairs captured for one retained run.
pub(super) struct Capture {
    pub first: u64,
    pub frames: Vec<[i16; 2]>,
}

impl Capture {
    /// Hand the pairs to the host. An empty capture publishes nothing.
    pub(super) fn publish(&self, audio: &mut dyn AudioSink) {
        if !self.frames.is_empty() {
            audio.push(PcmBatch {
                first: self.first,
                rate: top_audio::RATE,
                frames: &self.frames,
            });
        }
    }
}

pub(super) struct Audio {
    pub psg: T6w28,
    pub mixer: NgpMixer,
    pub output: Option<Capture>,
}

fn sink(output: &mut Option<Capture>) -> impl FnMut(u64, [i16; 2]) + '_ {
    move |_, frame| {
        if let Some(capture) = output {
            capture.frames.push(frame);
        }
    }
}

/// Profiling stages of the mixer: each native visit is the T6W28 and DAC
/// work, each emitted pair the mix. Plain Play brackets nothing.
struct Taps<H>(H);

impl<H: Hooks> Brackets for Taps<H> {
    type Guard = H::Guard;
    fn visit(&mut self) -> H::Guard {
        self.0.work(Stage::T6w28, 1);
        self.0.scope(Stage::T6w28)
    }
    fn emit(&mut self) -> H::Guard {
        self.0.work(Stage::NgpMix, 1);
        self.0.scope(Stage::NgpMix)
    }
}

const ORDERED: &str = "NGP audio effect ticks never move backwards";

impl Audio {
    pub(super) const fn new() -> Self {
        Self {
            psg: T6w28::power_on(),
            mixer: NgpMixer::power_on(),
            output: None,
        }
    }

    /// Start collecting indexed pairs into a side buffer outside the machine state.
    pub(super) fn arm(&mut self) {
        self.output = Some(Capture {
            first: self.mixer.index(),
            frames: Vec::new(),
        });
    }

    /// Complete all work in `[frontier, until)`.
    pub(super) fn advance(&mut self, until: u64, hooks: impl Hooks) {
        let Self { psg, mixer, output } = self;
        mixer
            .advance_to_with(psg, until, sink(output), &mut Taps(hooks))
            .expect(ORDERED);
    }

    /// Route a main-bus write in `$A0..=$A3` or `$B8` at its effect tick.
    pub(super) fn main_write(&mut self, address: u32, byte: u8, at: u64, hooks: impl Hooks) {
        let Self { psg, mixer, output } = self;
        let out = sink(output);
        let taps = &mut Taps(hooks);
        let result = match address {
            0xa0 => mixer.write_psg_with(psg, at, Port::Right, byte, out, taps),
            0xa1 => mixer.write_psg_with(psg, at, Port::Left, byte, out, taps),
            0xa2 => mixer.write_dac_with(psg, at, Port::Right, byte, out, taps),
            0xa3 => mixer.write_dac_with(psg, at, Port::Left, byte, out, taps),
            0xb8 => mixer.write_source_with(psg, at, byte, out, taps),
            _ => return,
        };
        result.expect(ORDERED);
    }

    /// Route a sound-CPU memory write in `$4000..=$4001` at its effect tick.
    pub(super) fn sound_write(&mut self, address: u32, byte: u8, at: u64, hooks: impl Hooks) {
        let Self { psg, mixer, output } = self;
        let port = match address {
            0x4000 => Port::Right,
            0x4001 => Port::Left,
            _ => return,
        };
        mixer
            .write_psg_with(psg, at, port, byte, sink(output), &mut Taps(hooks))
            .expect(ORDERED);
    }
}
