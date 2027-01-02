// SPDX-License-Identifier: MPL-2.0
//! The board between two public cuts, without the ticks where nothing
//! happens and with the sound side behind the main CPU.
//!
//! ## Fast path (docs/process/FAST-PATHS.md)
//! - **Replaces:** the loop of `Board::advance`, which visits every crystal
//!   tick, and `Hardware::sound_edge`, which visits every Z80 clock.
//! - **Class:** Proved. State, picture and sound are the same at every cut.
//! - **Off switch:** `Board::advance`. Guards 5 and 6 have their own one,
//!   `Board::set_balanced`, which is off in the Accurate profile (ADR-0076).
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
//! 4. Between two edges the main CPU moves whole transfers in its ROM, work
//!    RAM and sprite lists (`top_v60::Direct`). Its interrupt input holds
//!    for that time, because only a device, the sound side or a write to the
//!    controller can change it. The run stops before any of them.
//! 5. While the main CPU only waits in that memory, whole turns of its loop
//!    pass at once (`V60::period`). Nothing that it reads changes before the
//!    next edge, and it changes nothing that the sound side could see, so the
//!    sound side may run ahead of it up to that edge, or up to the last turn
//!    if the program counts them. If source 2 is open, the sound side stays
//!    before the port write that raises it, and the turns end at that write
//!    too.
//! 6. While the sound CPU only waits for a flag in shared RAM or in the
//!    status of an FM chip, whole turns of its loop pass at once
//!    (`watch.rs`). The proof names the first tick at which a polled chip or
//!    the interrupt of FM A can change. Up to there the sound devices run
//!    first and the Z80 follows them, and it cannot raise source 2. Before
//!    each access of the main CPU to shared memory or to a latch of the
//!    sound side the Z80 comes to the present tick as ever, so neither CPU
//!    writes into the past of the other. Such a write, a write to the reset
//!    and bank latch and the end of the run also end the proof.

use crate::{Board, Event, Hardware, bus::Ear};
use top_v60::V60;
use top_z80::Z80;

/// Longest turn of a waiting loop, in strobes.
const LONGEST: u64 = 256;

struct Sound<'a, F> {
    cpu: &'a mut Z80,
    emit: F,
}

impl<F: FnMut(u64, [i16; 2])> Ear for Sound<'_, F> {
    fn hear(&mut self, hw: &mut Hardware) {
        hw.hear(self.cpu, hw.clock.tick - 1, false, &mut self.emit);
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
            tick += hw.private(main, &mut sound, tick);
            if tick >= hw.lag.wake {
                break;
            }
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
    hw.hear(sound.cpu, end, false, &mut sound.emit);
    hw.settle_sound(end);
    hw.sound.follow(end / 24, &mut |_| {});
    hw.scan();
}

impl Hardware {
    /// Whether the main CPU would take source 2 if the sound side raised it.
    const fn open(&self) -> bool {
        (self.irq[6] | self.irq[7]) & 4 == 0
    }

    /// Let the main CPU work in its own memory from the strobe at `tick` and
    /// return the ticks that passed. See guard 4.
    fn private<F: FnMut(u64, [i16; 2])>(
        &mut self,
        cpu: &mut V60,
        sound: &mut Sound<'_, F>,
        tick: u64,
    ) -> u64 {
        let wake = self.lag.wake;
        let stop = if self.open() {
            wake.min(self.lag.reply + 1)
        } else {
            wake
        };
        if stop <= tick {
            return 0;
        }
        cpu.set_int(self.vector().is_some());
        let passed = 2 * cpu.run(self, (stop - tick).div_ceil(2));
        if cpu.looping() && tick + passed < wake {
            passed + self.wait(cpu, sound, tick + passed)
        } else {
            passed
        }
    }

    /// Let whole turns of a waiting loop pass from the strobe at `tick` and
    /// return their ticks. Only the sound side moves. See guard 5.
    fn wait<F: FnMut(u64, [i16; 2])>(
        &mut self,
        cpu: &mut V60,
        sound: &mut Sound<'_, F>,
        tick: u64,
    ) -> u64 {
        self.clock.tick = tick;
        if self.open() && tick > self.lag.reply {
            sound.hear(self);
        }
        cpu.set_int(self.vector().is_some());
        let Some(turn) = cpu.period(self, LONGEST) else {
            return 0;
        };
        let last = tick.saturating_add(turn.most.saturating_mul(2 * turn.strobes));
        let mut stop = self.lag.wake.min(last);
        if self.open() {
            self.hear(sound.cpu, stop - 1, true, &mut sound.emit);
            stop = stop.min(self.lag.reply + 1);
        }
        let count = stop.saturating_sub(tick).div_ceil(2) / turn.strobes;
        cpu.pass(turn, count);
        2 * count * turn.strobes
    }

    /// One edge of the main CPU, after the sound side if it can see it.
    fn strobe(&mut self, cpu: &mut V60, sound: &mut impl Ear) {
        if self.open() && self.clock.tick > self.lag.reply {
            sound.hear(self);
        }
        self.main_edge(cpu, sound, &mut |_| {});
    }

    /// Run the sound side through every edge up to `until`. With `hold` it
    /// stays before a port write that raises source 2.
    fn hear(
        &mut self,
        cpu: &mut Z80,
        until: u64,
        hold: bool,
        emit: &mut impl FnMut(u64, [i16; 2]),
    ) {
        loop {
            let wake = self.sound_wake();
            let limit = self.lag.watch.proof().map(|proof| proof.limit);
            // A waiting Z80 can come after the devices.
            if limit.is_none_or(|limit| wake > until || wake >= limit) {
                let last = until.min(wake - 1).min(limit.unwrap_or(wake) - 1);
                let stop = last / 4;
                if self.listen(cpu, stop, hold) {
                    break;
                }
                if self.lag.edge < stop || self.sound_wake() != wake {
                    continue;
                }
                if limit.is_some_and(|limit| last == limit - 1) {
                    self.lag.disturb();
                    continue;
                }
                if wake > until {
                    break;
                }
            }
            self.settle_sound(wake - 1);
            self.devices::<false, true>(wake, &mut |event| {
                if let Event::Stereo(sample) = event {
                    emit(wake, sample);
                }
            });
        }
        self.lag.reply = match self.lag.watch.proof() {
            Some(proof) => proof.limit,
            None => self.next_reply(cpu),
        };
    }
}
