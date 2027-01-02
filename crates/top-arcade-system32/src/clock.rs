// SPDX-License-Identifier: MPL-2.0
//! Exact integer fractions for the independent oscillators (crate notes
//! 2 and 3). The common multiple of the dot, sound, timer and command
//! rates is the number of subdivisions of a single crystal period.
//! A countdown therefore fits even for the longest 12-bit timer.

use alloc::vec::Vec;
use core::ops::Range;

use crate::{
    AUDIO_HZ, DOT_HZ, Event, HEIGHT, Hardware, MASTER_HZ, WIDTH, video::Reach, watch::Watch,
};
use top_state::Pod;

const UNIT: u64 = 510_900_000_000;
const SECOND: u64 = UNIT * MASTER_HZ as u64;
const PIXEL: u64 = SECOND / DOT_HZ as u64;
const SAMPLES: u64 = SECOND / AUDIO_HZ as u64;
const PCM: u64 = SECOND / 12_500_000 * 384;
const COMMAND: u64 = SECOND / 20_000;
const FRAME: u64 = SECOND / 60;
const COUNTS: [u64; 2] = [UNIT * 4096, SECOND / 50_000_000 * 4096];
const INACTIVE: u64 = u64::MAX;
/// The first tick that a saved board cannot have, over 4,500 years after
/// power-on. No sum of a tick and a wait wraps below it.
pub(super) const MAX_TICK: u64 = 1 << 62;
const DOTS: u32 = 416 * 262;
const VISIBLE: u32 = 416 * 224;
const _: () = assert!(PIXEL * DOTS as u64 == FRAME);
const _: () = assert!(VISIBLE as usize == WIDTH * HEIGHT);

#[derive(Clone, Copy, Pod)]
pub(super) struct Clock {
    #[id(1)]
    pub tick: u64,
    #[id(2)]
    dot: u32,
    #[id(3)]
    due: [u64; 6],
}

impl Clock {
    pub const POWER: Self = Self {
        tick: 0,
        dot: 0,
        due: [PIXEL, INACTIVE, PCM, SAMPLES, INACTIVE, INACTIVE],
    };

    pub fn reset_timers(&mut self) {
        self.due[4..].fill(INACTIVE);
    }

    pub fn reload(&mut self, timer: usize, count: u16) {
        let n = u64::from(count & 0xfff);
        if n != 0 {
            self.due[4 + timer] = n * COUNTS[timer];
        }
    }

    /// Dots since the start of the field.
    pub const fn beam(self) -> usize {
        self.dot as usize
    }

    /// The counters at `tick`, with both timers stopped.
    pub fn at(tick: u64) -> Self {
        let now = u128::from(tick) * u128::from(UNIT);
        let phase = |period: u64| u64::try_from(now % u128::from(period)).unwrap_or_default();
        let elapsed = phase(FRAME);
        let command = if now >= u128::from(FRAME) && elapsed < COMMAND {
            COMMAND - elapsed
        } else {
            INACTIVE
        };
        Self {
            tick,
            dot: u32::try_from(elapsed / PIXEL).unwrap_or_default(),
            due: [
                PIXEL - phase(PIXEL),
                command,
                PCM - phase(PCM),
                SAMPLES - phase(SAMPLES),
                INACTIVE,
                INACTIVE,
            ],
        }
    }

    pub fn valid(self) -> bool {
        let grid = Self::at(self.tick);
        self.tick < MAX_TICK
            && self.dot == grid.dot
            && self.due[..4] == grid.due[..4]
            && self.due[4..]
                .iter()
                .zip(COUNTS)
                .all(|(&left, period)| left == INACTIVE || (1..=period * 4095).contains(&left))
    }
}

/// How far each side of the board has counted (`play.rs`). Both stand at
/// the present tick at every public cut.
#[derive(Default)]
pub(super) struct Lag {
    /// Tick up to which the beam, the object service and the timers have
    /// counted.
    pub field: u64,
    /// Tick up to which the PCM and output sample counters have counted.
    pub sound: u64,
    /// Next Z80 clock to run.
    pub edge: u64,
    /// The main CPU stops short of this tick, zero to look again at once.
    pub wake: u64,
    /// First tick at which the sound CPU could raise source 2.
    pub reply: u64,
    /// The same tick if the sound side stays before that port write, and the
    /// main CPU was taken back to it.
    pub held: u64,
    /// The bytes under the writes of the main CPU ahead of the sound side,
    /// oldest first: address, count and data. Empty at every public cut.
    pub old: Vec<(u32, u8, u64)>,
    /// What the beam can read in video RAM with the present registers.
    pub reach: Reach,
    /// Beam lines with dots that wait at some time before the end of the
    /// present run of the main CPU.
    pub lines: Range<usize>,
    /// Address and count of every write that was taken back.
    #[cfg(test)]
    pub undone: Vec<(u32, u8)>,
    /// The waiting loops of the sound CPU.
    pub watch: Watch,
}

impl Lag {
    /// The main CPU is about to change something that the sound CPU can see.
    /// The sound side stands just before the present tick.
    pub fn disturb(&mut self) {
        if self.watch.disturb() {
            // Ask again when it could raise source 2.
            self.reply = 0;
        }
    }
}

impl Hardware {
    /// Both sides of the board stand at the present tick.
    pub fn catch_up(&mut self) {
        let tick = self.clock.tick;
        self.lag = Lag {
            field: tick,
            sound: tick,
            edge: tick / 4,
            old: core::mem::take(&mut self.lag.old),
            reach: self.video.reach(),
            #[cfg(test)]
            undone: core::mem::take(&mut self.lag.undone),
            ..Lag::default()
        };
        self.sound.stand_at(tick / 24);
    }

    /// Count the quiet ticks of the beam and the timers up to the present.
    pub fn settle(&mut self) {
        let time = (self.clock.tick - self.lag.field) * UNIT;
        if time == 0 {
            return;
        }
        self.lag.field = self.clock.tick;
        for i in [1, 4, 5] {
            let due = &mut self.clock.due[i];
            if *due != INACTIVE {
                *due -= time;
            }
        }
        let pixel = &mut self.clock.due[0];
        if *pixel > time {
            *pixel -= time;
        } else {
            let dots = (time - *pixel) / PIXEL + 1;
            *pixel = *pixel + dots * PIXEL - time;
            self.clock.dot += u32::try_from(dots).unwrap_or_default();
        }
    }

    /// Count the quiet ticks of the sound counters up to `tick`.
    pub fn settle_sound(&mut self, tick: u64) {
        let time = (tick - self.lag.sound) * UNIT;
        self.lag.sound = tick;
        for due in &mut self.clock.due[2..4] {
            *due -= time;
        }
    }

    /// First tick after the present that needs the field devices: a blank
    /// edge, the object service, a timer or the end of an EEPROM operation.
    pub fn field_wake(&mut self) -> u64 {
        self.settle();
        let clock = &self.clock;
        let edge = if clock.dot < VISIBLE { VISIBLE } else { DOTS };
        let field = clock.due[0] + u64::from(edge - clock.dot - 1) * PIXEL;
        let left = [1, 4, 5]
            .map(|i| clock.due[i])
            .into_iter()
            .fold(field, u64::min);
        let serial = self.io.memory.busy_until().unwrap_or(u64::MAX);
        (clock.tick + left.div_ceil(UNIT)).min(serial.max(clock.tick + 1))
    }

    /// First tick after the counted ones that needs the sound devices: a PCM
    /// frame, an output sample or an FM slot that can change its interrupt.
    pub fn sound_wake(&self) -> u64 {
        let left = self.clock.due[2].min(self.clock.due[3]);
        (self.lag.sound + left.div_ceil(UNIT)).min(self.sound.due.saturating_mul(24))
    }

    /// Beam lines with dots that wait at `tick` or were passed by then.
    pub fn waiting(&self, tick: u64) -> Range<usize> {
        let time = tick.saturating_sub(self.lag.field) * UNIT;
        let dots = usize::try_from(time / PIXEL + 1).unwrap_or(WIDTH * HEIGHT);
        self.video.waiting(self.clock.beam() + dots)
    }

    /// Draw the dots that the beam has passed. Call it before a change that
    /// the following dots must not share with them.
    pub fn scan(&mut self) {
        self.settle();
        self.video.scan(
            &self.rom.tiles,
            self.io.display(),
            self.io.bank(),
            self.clock.beam(),
        );
    }

    fn pixel<const DRAW: bool>(&mut self, emit: &mut impl FnMut(Event)) {
        let position = self.clock.beam();
        if DRAW && position < WIDTH * HEIGHT {
            self.video.dot(
                &self.rom.tiles,
                self.io.display(),
                self.io.bank(),
                position % WIDTH,
                position / WIDTH,
            );
            self.video.seek(position + 1);
        }
        self.clock.dot += 1;
        if self.clock.beam() == WIDTH * HEIGHT {
            self.scan();
            self.irq[7] |= 1;
            emit(Event::VBlank {
                width: self.video.width(),
            });
        } else if self.clock.dot == DOTS {
            self.clock.dot = 0;
            self.video.seek(0);
            self.irq[7] |= 2;
            // Only an observed blank end arms command service. Power-on
            // starts on line zero without a preceding blank (U-5731).
            self.clock.due[1] = COMMAND;
            emit(Event::FrameStart);
        }
    }

    /// Every edge within the tick that ends at `tick`, in sub-tick order.
    /// The beam, the object service and the timers form the `FIELD` side.
    pub fn devices<const FIELD: bool, const SOUND: bool>(
        &mut self,
        tick: u64,
        emit: &mut impl FnMut(Event),
    ) {
        let mine = |i: usize| if matches!(i, 2 | 3) { SOUND } else { FIELD };
        if FIELD {
            self.lag.field = tick;
        }
        if SOUND {
            self.lag.sound = tick;
        }
        let mut left = UNIT;
        while left > 0 {
            let mut dt = left;
            for (i, &due) in self.clock.due.iter().enumerate() {
                if mine(i) {
                    dt = dt.min(due);
                }
            }
            for (i, due) in self.clock.due.iter_mut().enumerate() {
                if mine(i) && *due != INACTIVE {
                    *due -= dt;
                }
            }
            left -= dt;
            if FIELD && self.clock.due[0] == 0 {
                self.clock.due[0] = PIXEL;
                if SOUND {
                    self.pixel::<true>(emit);
                } else {
                    self.pixel::<false>(emit);
                }
            }
            if FIELD && self.clock.due[1] == 0 {
                self.clock.due[1] = INACTIVE;
                self.scan();
                if let Some(exhausted) = self.video.service(&self.rom.sprites) {
                    emit(Event::Objects { exhausted });
                }
            }
            for timer in 0..2_u8 {
                let remain = &mut self.clock.due[4 + usize::from(timer)];
                if FIELD && *remain == 0 {
                    *remain = INACTIVE;
                    self.irq[7] |= 8 << timer;
                    emit(Event::Timer(timer));
                }
            }
            if SOUND && self.clock.due[2] == 0 {
                self.clock.due[2] = PCM;
                self.sound.pcm(emit);
            }
            // A slot ends with its tick, after the edges inside that tick.
            let slot = (tick - u64::from(left != 0)) / 24;
            if SOUND && (FIELD || slot >= self.sound.due) {
                self.sound.follow(slot, emit);
            }
            if SOUND && self.clock.due[3] == 0 {
                self.clock.due[3] = SAMPLES;
                self.sound.follow(slot, emit);
                emit(Event::Stereo(self.sound.sample()));
            }
        }
    }
}
