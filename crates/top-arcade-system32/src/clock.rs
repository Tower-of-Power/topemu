// SPDX-License-Identifier: MPL-2.0
//! Exact integer fractions for the independent oscillators (crate notes
//! 2 and 3). The common multiple of the dot, sound, timer and command
//! rates is the number of subdivisions of a single crystal period.
//! A countdown therefore fits even for the longest 12-bit timer.

use crate::{AUDIO_HZ, DOT_HZ, Event, HEIGHT, Hardware, MASTER_HZ, WIDTH};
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
const DOTS: u32 = 416 * 262;
const _: () = assert!(PIXEL * DOTS as u64 == FRAME);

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

    pub fn valid(self) -> bool {
        let now = u128::from(self.tick) * u128::from(UNIT);
        let phase = |period: u64| u64::try_from(now % u128::from(period)).unwrap_or_default();
        let elapsed = phase(FRAME);
        let command = if now >= u128::from(FRAME) && elapsed < COMMAND {
            COMMAND - elapsed
        } else {
            INACTIVE
        };
        u64::from(self.dot) == elapsed / PIXEL
            && self.due[..4]
                == [
                    PIXEL - phase(PIXEL),
                    command,
                    PCM - phase(PCM),
                    SAMPLES - phase(SAMPLES),
                ]
            && self.due[4..]
                .iter()
                .zip(COUNTS)
                .all(|(&left, period)| left == INACTIVE || (1..=period * 4095).contains(&left))
    }
}

impl Hardware {
    /// Draw the dots that the beam has passed. Call it before a change that
    /// the following dots must not share with them.
    pub fn scan(&mut self) {
        self.video.scan(
            &self.rom.tiles,
            self.io.display(),
            self.io.bank(),
            self.clock.beam(),
        );
    }

    fn pixel(&mut self, emit: &mut impl FnMut(Event)) {
        let position = self.clock.beam();
        if self.video.by_dot && position < WIDTH * HEIGHT {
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

    pub fn devices(&mut self, emit: &mut impl FnMut(Event)) {
        let mut left = UNIT;
        while left > 0 {
            let dt = self.clock.due.iter().copied().fold(left, u64::min);
            for due in &mut self.clock.due {
                if *due != INACTIVE {
                    *due -= dt;
                }
            }
            left -= dt;
            if self.clock.due[0] == 0 {
                self.clock.due[0] = PIXEL;
                self.pixel(emit);
            }
            if self.clock.due[1] == 0 {
                self.clock.due[1] = INACTIVE;
                self.scan();
                if let Some(exhausted) = self.video.service(&self.rom.sprites) {
                    emit(Event::Objects { exhausted });
                }
            }
            for timer in 0..2_u8 {
                let remain = &mut self.clock.due[4 + usize::from(timer)];
                if *remain == 0 {
                    *remain = INACTIVE;
                    self.irq[7] |= 8 << timer;
                    emit(Event::Timer(timer));
                }
            }
            if self.clock.due[2] == 0 {
                self.clock.due[2] = PCM;
                self.sound.pcm(emit);
            }
            if left == 0 && self.clock.tick % 24 == 0 {
                self.sound.slot(emit);
            }
            if self.clock.due[3] == 0 {
                self.clock.due[3] = SAMPLES;
                emit(Event::Stereo(self.sound.sample()));
            }
        }
    }
}
