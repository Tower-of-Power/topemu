// SPDX-License-Identifier: MPL-2.0
//! POKEY clocks and matching mixer edges owed by a single execution pass.

use top_6502::Direction;

use super::{COLOUR_TICKS, Machine, board::Select, output::Output};

#[derive(Default)]
pub(super) struct LazyAudio {
    first: u64,
    owed: u16,
    remaining: u16,
    quiet_prefix: u16,
    // A DMA read may settle the current edge before the normal mixer call.
    pub(super) deferred_current: bool,
}

impl Machine {
    #[inline]
    pub(super) fn clock_lazy_audio(&mut self, at: u64, eager: bool, output: &mut Output<'_>) {
        if eager {
            self.settle_audio(output);
        } else {
            if output.lazy_audio.remaining == 0 {
                if output.lazy_audio.owed != 0 {
                    self.flush_audio_batch(output);
                }
                // The first input clock after a split must restore the steady drive.
                if !self.board.drive.has_split() {
                    (output.lazy_audio.remaining, output.lazy_audio.quiet_prefix) =
                        self.pokey.constant_half_clocks();
                }
            }
            let batch = &mut output.lazy_audio;
            if batch.remaining != 0 {
                if batch.owed == 0 {
                    batch.first = at;
                }
                batch.owed += 1;
                batch.remaining -= 1;
                batch.deferred_current = true;
                return;
            }
        }
        self.clock_pokey();
        output.lazy_audio.deferred_current = false;
    }

    pub(super) fn settle_audio(&mut self, output: &mut Output<'_>) {
        output.lazy_audio.remaining = 0;
        if output.lazy_audio.owed != 0 {
            self.flush_audio_batch(output);
        }
    }

    fn flush_audio_batch(&mut self, output: &mut Output<'_>) {
        let clocks = core::mem::take(&mut output.lazy_audio.owed);
        self.pokey
            .advance_constant(clocks, output.lazy_audio.quiet_prefix);
        self.audio.clock_constant(
            output.lazy_audio.first,
            COLOUR_TICKS,
            clocks,
            self.pokey.audio().mixed,
            |index, pcm| output.pcm(index, pcm),
        );
    }
}

pub(super) fn needs_eager_audio(selected: Select, address: u16, direction: Direction) -> bool {
    // CONSOL writes can change both pot drive and the mixer speaker input.
    selected == Select::Pokey
        || selected == Select::Gtia
            && address & 0x1f == 0x1f
            && matches!(direction, Direction::Write(_))
}
