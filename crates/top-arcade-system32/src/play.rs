// SPDX-License-Identifier: MPL-2.0
//! The board between two public cuts, without the ticks where nothing
//! happens and with the sound side behind the main CPU.
//!
//! ## Fast path (docs/process/FAST-PATHS.md)
//! - **Replaces:** the loop of `Board::advance`, which visits every crystal
//!   tick, and `Hardware::sound_edge`, which visits every Z80 clock.
//! - **Class:** Proved. State, picture and sound are the same at every cut.
//! - **Off switch:** `Board::advance`.
//! - **Check:** the tests of `tests.rs` that run both on the same programs.
//!
//! ## Guard
//! 1. The counters of the beam, the object service, the timers and the
//!    EEPROM only count between two of their edges. The main CPU runs strobe
//!    by strobe up to the tick before the next edge. A timer reload or an
//!    I/O write can bring that edge closer, and the loop then looks again.
//! 2. The two CPUs meet in the shared RAM, the reset line of the I/O chip,
//!    the interrupt controller and source 2 of the main CPU. The sound side
//!    first hears everything before the present tick when the main CPU
//!    touches one of them. It also does so before a strobe that could see
//!    source 2, which takes a Z80 port write at least four clocks long.
//! 3. The sound side itself stops at each PCM frame, each output sample and
//!    each FM slot that can change the interrupt of FM A. Before a Z80 port
//!    write it goes back to the model, clock by clock, because the write can
//!    change the interrupt level that the CPU samples. It also does so while
//!    the reset line is low or its last edge is still to be taken.

use crate::{Board, Event, Hardware, bus::Ear};
use top_v60::V60;
use top_z80::Z80;

struct Sound<'a, F> {
    cpu: &'a mut Z80,
    emit: F,
}

impl<F: FnMut(u64, [i16; 2])> Ear for Sound<'_, F> {
    fn hear(&mut self, hw: &mut Hardware) {
        hw.hear(self.cpu, hw.clock.tick - 1, &mut self.emit);
    }
}

pub(super) fn run(board: &mut Board, ticks: u64, emit: impl FnMut(u64, [i16; 2])) {
    let Board { main, z80, hw } = board;
    let end = hw.clock.tick.saturating_add(ticks);
    let mut sound = Sound { cpu: z80, emit };
    hw.catch_up();
    while hw.clock.tick < end {
        let wake = hw.field_wake();
        hw.lag.wake = wake.min(end.saturating_add(1));
        let mut tick = (hw.clock.tick + 2) & !1;
        while tick < hw.lag.wake {
            hw.clock.tick = tick;
            hw.strobe(main, &mut sound);
            tick += 2;
        }
        if hw.lag.wake == 0 {
            continue;
        }
        if wake > end {
            break;
        }
        hw.clock.tick = wake - 1;
        hw.settle();
        hw.clock.tick = wake;
        hw.io.memory.advance(wake);
        hw.devices::<true, false>(wake, &mut |_| {});
        if wake % 2 == 0 {
            hw.strobe(main, &mut sound);
        }
    }
    hw.clock.tick = end;
    hw.hear(sound.cpu, end, &mut sound.emit);
    hw.settle_sound(end);
    hw.sound.follow(end / 24, &mut |_| {});
    hw.scan();
}

impl Hardware {
    /// One edge of the main CPU, after the sound side if it can see it.
    fn strobe(&mut self, cpu: &mut V60, sound: &mut impl Ear) {
        let open = (self.irq[6] | self.irq[7]) & 4 == 0;
        if open && self.clock.tick > self.lag.reply {
            sound.hear(self);
        }
        self.main_edge(cpu, sound, &mut |_| {});
    }

    /// Run the sound side through every edge up to `until`.
    fn hear(&mut self, cpu: &mut Z80, until: u64, emit: &mut impl FnMut(u64, [i16; 2])) {
        loop {
            let wake = self.sound_wake();
            let stop = until.min(wake - 1) / 4;
            self.listen(cpu, stop);
            if self.lag.edge < stop || self.sound_wake() != wake {
                continue;
            }
            if wake > until {
                break;
            }
            self.settle_sound(wake - 1);
            self.devices::<false, true>(wake, &mut |event| {
                if let Event::Stereo(sample) = event {
                    emit(wake, sample);
                }
            });
        }
        self.lag.reply = self.next_reply(cpu);
    }
}
