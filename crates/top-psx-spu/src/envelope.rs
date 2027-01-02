// SPDX-License-Identifier: MPL-2.0
//! The two volume generators: the envelope of a voice and the volume sweep
//! (crate header, notes 7 to 9).

use top_state::pod_struct;

/// Highest level.
const MAX: i16 = i16::MAX;

/// How a level moves.
#[derive(Clone, Copy)]
struct Slope {
    /// Shift in bits 6..2 and step in bits 1..0.
    rate: u8,
    /// The rate that stands still.
    frozen: u8,
    exponential: bool,
    falling: bool,
    /// The step is taken from the negative set, -8 to -5.
    negative: bool,
}

impl Slope {
    /// Advances the counter by one sample. Returns the change of the level
    /// if one is due (note 7).
    const fn advance(self, counter: &mut u16, level: i16) -> Option<i16> {
        let shift = self.rate >> 2;
        let mut step = 7 - (self.rate & 3) as i32;
        if self.negative {
            step = !step;
        }
        step <<= 11u8.saturating_sub(shift);
        // Zero from shift 27 on.
        let mut count = (0x8000u32 >> shift.saturating_sub(11)) as u16;
        if self.exponential && self.falling {
            step = (step * level as i32) >> 15;
        } else if self.exponential && level & MAX >= 0x6000 {
            match shift {
                0..=9 => step >>= 2,
                10 => {
                    step >>= 1;
                    count >>= 1;
                }
                _ => count >>= 2,
            }
        }
        if count == 0 && self.rate != self.frozen {
            count = 1;
        }
        *counter = counter.wrapping_add(count);
        if *counter & 0x8000 == 0 {
            return None;
        }
        *counter = 0;
        Some(step as i16)
    }
}

/// The phases of a voice envelope.
pub(crate) mod phase {
    pub(crate) const ATTACK: u8 = 0;
    pub(crate) const DECAY: u8 = 1;
    pub(crate) const SUSTAIN: u8 = 2;
    pub(crate) const RELEASE: u8 = 3;
}

/// The envelope of one voice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Envelope {
    phase: u8,
    pub(crate) level: i16,
    counter: u16,
}

pod_struct!(Envelope { 1 => phase: u8 => 0 .. 4, 2 => level: i16, 3 => counter: u16 });

impl Envelope {
    pub(crate) const RESET: Self = Self {
        phase: phase::RELEASE,
        level: 0,
        counter: 0,
    };

    pub(crate) const fn is_valid(self) -> bool {
        self.phase <= phase::RELEASE
    }

    /// Attack, decay, sustain and release are numbered 0 through 3.
    pub(crate) const fn phase(self) -> u8 {
        self.phase
    }

    /// Key on.
    pub(crate) const fn start(&mut self) {
        *self = Self {
            phase: phase::ATTACK,
            level: 0,
            counter: 0,
        };
    }

    /// Key off.
    pub(crate) const fn release(&mut self) {
        if self.phase != phase::RELEASE {
            self.phase = phase::RELEASE;
            self.counter = 0;
        }
    }

    /// Silence at once.
    pub(crate) const fn cut(&mut self) {
        self.phase = phase::RELEASE;
        self.level = 0;
    }

    /// Advances by one sample. `first` and `second` are the two envelope
    /// registers of the voice.
    pub(crate) const fn step(&mut self, first: u16, second: u16) {
        if self.phase == phase::ATTACK && self.level == MAX {
            self.phase = phase::DECAY;
        }
        let slope = match self.phase {
            phase::ATTACK => Slope {
                rate: ((first >> 8) & 0x7f) as u8,
                frozen: 0x7f,
                exponential: first & 0x8000 != 0,
                falling: false,
                negative: false,
            },
            phase::DECAY => Slope {
                rate: ((first >> 2) & 0x3c) as u8,
                frozen: 0x7c,
                exponential: true,
                falling: true,
                negative: true,
            },
            phase::SUSTAIN => {
                let falling = second & 0x4000 != 0;
                Slope {
                    rate: ((second >> 6) & 0x7f) as u8,
                    frozen: 0x7f,
                    exponential: second & 0x8000 != 0,
                    falling,
                    negative: falling,
                }
            }
            _ => Slope {
                rate: ((second << 2) & 0x7c) as u8,
                frozen: 0x7c,
                exponential: second & 0x20 != 0,
                falling: true,
                negative: true,
            },
        };
        let Some(step) = slope.advance(&mut self.counter, self.level) else {
            return;
        };
        let next = self.level.wrapping_add(step);
        // A level that software made negative may rise back in the attack.
        let left_range = next < 0 && (self.phase != phase::ATTACK || self.level >= 0);
        self.level = match (left_range, slope.falling) {
            (false, _) => next,
            (true, true) => 0,
            (true, false) => MAX,
        };
        if self.phase == phase::DECAY {
            let sustain = ((first & 0xf) as i32 + 1) << 11;
            if (self.level as i32) < sustain {
                self.phase = phase::SUSTAIN;
            }
        }
    }
}

/// The present value of a volume register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Volume {
    pub(crate) level: i16,
    counter: u16,
}

pod_struct!(Volume { 1 => level: i16, 2 => counter: u16 });

impl Volume {
    pub(crate) const RESET: Self = Self {
        level: 0,
        counter: 0,
    };

    /// Applies the volume to a sample.
    pub(crate) const fn apply(self, sample: i32) -> i32 {
        (sample * self.level as i32) >> 15
    }

    /// Advances by one sample under the value of the register (note 8).
    #[inline]
    pub(crate) const fn step(&mut self, control: u16) {
        if control & 0x8000 == 0 {
            self.level = (control << 1) as i16;
        } else {
            self.sweep(control);
        }
    }

    /// Advances a sweep by one sample.
    #[inline(never)]
    const fn sweep(&mut self, control: u16) {
        let exponential = control & 0x4000 != 0;
        let falling = control & 0x2000 != 0;
        let inverted = control & 0x1000 != 0;
        let below = self.level < 0;
        if falling && !(inverted && exponential) && (self.level == 0 || below != inverted) {
            self.level = 0;
            return;
        }
        let slope = Slope {
            rate: (control & 0x7f) as u8,
            frozen: 0x7f,
            exponential,
            falling,
            negative: falling != inverted || (falling && exponential),
        };
        let distance = if inverted && !(falling && exponential) {
            !self.level
        } else {
            self.level
        };
        let Some(step) = slope.advance(&mut self.counter, distance) else {
            return;
        };
        let limit = if inverted { i16::MIN } else { MAX };
        if !falling && self.level == limit {
            return;
        }
        let next = self.level.wrapping_add(step);
        let passed = !falling && (next < 0) != below && (next < 0) != inverted;
        self.level = if passed { limit } else { next };
    }
}
