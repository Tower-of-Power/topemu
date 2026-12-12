// SPDX-License-Identifier: MPL-2.0
use top_state::{pod_enum, pod_struct};

use super::{Patch, STEPS, Voice};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
enum Stage {
    Attack,
    Decay,
    Sustain,
    #[default]
    Release,
}

pod_enum!(Stage: u8 { Attack = 0, Decay = 1, Sustain = 2, Release = 3 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cell {
    level: u8,
    stage: Stage,
}

pod_struct!(Cell { 1 => level: u8, 2 => stage: Stage });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Gate {
    key: bool,
    floor: bool,
    restart: bool,
}

pod_struct!(Gate { 1 => key: bool, 2 => floor: bool, 3 => restart: bool });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rate {
    number: u8,
    inhibited: bool,
}

pod_struct!(Rate { 1 => number: u8, 2 => inhibited: bool });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Strobes {
    rate_hi: u8,
    high: u8,
    low: u8,
    sustain: u8,
}

pod_struct!(Strobes { 1 => rate_hi: u8, 2 => high: u8, 3 => low: u8, 4 => sustain: u8 });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Timer {
    word: u32,
    carry: u8,
    running_shift: u8,
    locked_shift: u8,
    locked_low: u8,
    stopped: bool,
    phase: u8,
    sampled_phase: u8,
}

pod_struct!(Timer {
    1 => word: u32, 2 => carry: u8, 3 => running_shift: u8, 4 => locked_shift: u8,
    5 => locked_low: u8, 6 => stopped: bool, 7 => phase: u8, 8 => sampled_phase: u8,
});

impl Timer {
    fn clock(&mut self, step: u8, test_bit: Option<u8>) {
        let before = self.word;
        let increment = if self.phase != 3 {
            0
        } else if step == 0 {
            1
        } else {
            self.carry
        };
        let sum = (self.word & 1) + u32::from(increment);
        self.word = (self.word >> 1) | ((sum & 1) << 17);
        self.carry = (sum >> 1) as u8;
        if let Some(bit) = test_bit {
            self.word = (self.word & !(1 << 16)) | (u32::from(bit) << 16);
        }
        let bit = self.word & (1 << 16) != 0;
        if bit && !self.stopped {
            self.running_shift = step;
        }
        self.stopped |= bit;
        if step == 0 {
            if self.sampled_phase & 1 != 0 {
                self.locked_low = (before & 3) as u8;
                self.locked_shift = if self.running_shift <= 13 {
                    self.running_shift
                } else {
                    0
                };
                self.running_shift = 0;
            }
            self.stopped = false;
        }
        self.sampled_phase = self.phase;
        if step == STEPS - 1 {
            self.phase = (self.phase + 1) & 3;
        }
    }

    fn strobes(self, rate: Rate, sustain: u8) -> Strobes {
        const HIGH: [u8; 4] = [0b0000, 0b0001, 0b0101, 0b0111];
        let rate_hi = rate.number >> 2;
        let rate_lo = rate.number & 3;
        let high = (HIGH[usize::from(rate_lo)] >> self.locked_low) & 1;
        let low = if rate_hi >= 12 || rate.inhibited {
            0
        } else {
            match (self.locked_shift + rate_hi) & 15 {
                12 => 1,
                13 => rate_lo >> 1,
                14 => rate_lo & 1,
                _ => 0,
            }
        };
        Strobes {
            rate_hi,
            high,
            low,
            sustain,
        }
    }
}

impl Cell {
    fn sample(self, patch: Patch, key: bool, sustain: bool, voice: Voice) -> (Gate, Rate) {
        let floor = self.level >= 124;
        let restart = self.stage == Stage::Release && key && floor;
        let programmed = match self.stage {
            _ if !key && voice == Voice::Modulator => 0,
            _ if !key && !sustain && voice == Voice::Carrier && !patch.sustained() => 7,
            Stage::Release if restart => patch.attack_decay >> 4,
            Stage::Release if key => 12,
            Stage::Attack => patch.attack_decay >> 4,
            Stage::Decay => patch.attack_decay & 15,
            Stage::Sustain if patch.sustained() => 0,
            Stage::Release if sustain => 5,
            Stage::Release | Stage::Sustain => patch.sustain_release & 15,
        };
        let index = (patch.block << 1) | ((patch.fnum >> 8) as u8);
        let offset = if patch.flags & 0x10 != 0 {
            index
        } else {
            index >> 2
        };
        let mut number = (programmed << 2) + offset;
        if number >= 64 {
            number = 0x3c | (offset & 3);
        }
        (
            Gate {
                key,
                floor,
                restart,
            },
            Rate {
                number,
                inhibited: programmed == 0,
            },
        )
    }

    fn update(&mut self, gate: Gate, strobes: Strobes, phase: u8) {
        let old = self.level;
        let rate = strobes.rate_hi;
        let high = strobes.high;
        let at_sustain = old >> 3 == strobes.sustain;
        self.level = match self.stage {
            _ if gate.restart && rate == 15 => 0,
            Stage::Attack if gate.key && old != 0 && rate != 15 => {
                let shift = if rate < 12 {
                    strobes.low
                } else {
                    rate - 11 + high
                };
                if shift == 0 {
                    old
                } else {
                    (i16::from(old) + (!i16::from(old) >> (5 - shift))) as u8
                }
            }
            Stage::Attack => old,
            _ if gate.floor && !gate.restart => 127,
            _ if gate.restart || (self.stage == Stage::Decay && at_sustain) => old,
            _ => {
                let odd = phase & 1 != 0;
                let step = match rate {
                    0..=11 => u8::from(strobes.low != 0 && phase == 3),
                    12 => u8::from(if high != 0 { odd } else { phase == 3 }),
                    13 => u8::from(high != 0 || odd),
                    14 => 1 + high,
                    _ => 2,
                };
                old + step
            }
        };
        self.stage = match self.stage {
            _ if gate.restart => Stage::Attack,
            _ if !gate.key => Stage::Release,
            Stage::Attack if old == 0 => Stage::Decay,
            Stage::Decay if at_sustain => Stage::Sustain,
            stage => stage,
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Envelope {
    cells: [Cell; STEPS as usize],
    rate: Rate,
    strobes: Strobes,
    next_update: Gate,
    current_update: Gate,
    restarts: u16,
    timer: Timer,
    pub(super) attenuation: u8,
    pub(super) silent: bool,
    level_bias: u8,
}

impl Default for Envelope {
    fn default() -> Self {
        Self {
            cells: [Cell {
                level: 127,
                stage: Stage::Release,
            }; STEPS as usize],
            rate: Rate::default(),
            strobes: Strobes::default(),
            next_update: Gate::default(),
            current_update: Gate::default(),
            restarts: 0,
            timer: Timer::default(),
            attenuation: 127,
            silent: false,
            level_bias: 0,
        }
    }
}

pod_struct!(Envelope {
    1 => cells: [Cell; STEPS as usize], 2 => rate: Rate, 3 => strobes: Strobes,
    4 => next_update: Gate, 5 => current_update: Gate, 6 => restarts: u16,
    7 => timer: Timer, 8 => attenuation: u8, 9 => silent: bool, 10 => level_bias: u8,
});

impl Envelope {
    pub(super) fn restart(&self, carrier_style: bool) -> bool {
        let bit = if carrier_style { 0 } else { 15 };
        self.restarts & (1 << bit) != 0
    }

    pub(super) fn clock(&mut self, step: u8, patch: Patch, am: u8, test: u8, bus: u8) {
        self.timer
            .clock(step, (test & 8 != 0).then_some((bus >> 2) & 1));
        let update = (step + STEPS - 2) % STEPS;
        let output = (step + STEPS - 1) % STEPS;
        let raw = self.cells[usize::from(output)].level;
        self.cells[usize::from(update)].update(
            self.current_update,
            self.strobes,
            self.timer.sampled_phase,
        );
        self.current_update = self.next_update;
        self.strobes = self.timer.strobes(self.rate, patch.sustain_release >> 4);
        self.silent = raw == 127;
        let am = if patch.flags & 0x80 != 0 { am } else { 0 };
        self.attenuation = if test & 1 != 0 {
            0
        } else {
            (u16::from(raw) + u16::from(self.level_bias) + u16::from(am)).min(127) as u8
        };
    }

    pub(super) fn capture(
        &mut self,
        step: u8,
        patch: Patch,
        key: bool,
        sustain: bool,
        voice: Voice,
    ) {
        const KSL: [u8; 16] = [
            0, 32, 40, 45, 48, 51, 53, 55, 56, 58, 59, 60, 61, 62, 63, 64,
        ];
        (self.next_update, self.rate) =
            self.cells[usize::from(step)].sample(patch, key, sustain, voice);
        self.restarts = (self.restarts << 1) | u16::from(self.next_update.restart);
        let ksl = if patch.ksl == 0 {
            0
        } else {
            let base = KSL[usize::from(patch.fnum >> 5)].saturating_sub((8 - patch.block) << 3);
            (base << 1) >> (3 - patch.ksl)
        };
        self.level_bias = ksl + (patch.total_level << 1);
    }

    pub(super) fn valid(&self) -> bool {
        self.cells.iter().all(|cell| cell.level <= 127)
            && self.attenuation <= 127
            && self.level_bias <= 238
            && self.rate.number <= 63
            && self.strobes.rate_hi <= 15
            && self.strobes.high <= 1
            && self.strobes.low <= 1
            && self.strobes.sustain <= 15
            && self.timer.word < 1 << 18
            && self.timer.carry <= 1
            && self.timer.running_shift < STEPS
            && self.timer.locked_shift <= 13
            && self.timer.locked_low <= 3
            && self.timer.phase <= 3
            && self.timer.sampled_phase <= 3
    }
}
