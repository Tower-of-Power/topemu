// SPDX-License-Identifier: MPL-2.0
use top_state::{pod_enum, pod_struct};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Stage {
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

pod_enum!(Stage: u8 { Off = 0, Attack = 1, Decay = 2, Sustain = 3, Release = 4 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Operator {
    pub(crate) phase: u32,
    pub(crate) level: u16,
    pub(crate) stage: Stage,
    pub(crate) manual: bool,
}

pod_struct!(Operator {
    1 => phase: u32,
    2 => level: u16,
    3 => stage: Stage,
    4 => manual: bool,
});

impl Default for Operator {
    fn default() -> Self {
        Self {
            phase: 0,
            level: 1023,
            stage: Stage::Off,
            manual: false,
        }
    }
}

impl Operator {
    pub(crate) fn set_keys(&mut self, manual: bool, csm: bool, kc: u8, ar: u8, tick: u32) {
        self.key_edge(self.manual || csm, manual || csm, kc, ar, tick);
        self.manual = manual;
    }

    pub(crate) fn key_edge(&mut self, old: bool, new: bool, kc: u8, ar: u8, tick: u32) {
        match (old, new) {
            (false, true) => {
                self.phase = 0;
                self.stage = Stage::Attack;
                let rate = effective_rate(ar & 31, kc >> (5 - (ar >> 6)));
                let (increment, _) = cadence(rate, tick, true);
                self.attack(increment);
            }
            (true, false)
                if matches!(self.stage, Stage::Attack | Stage::Decay | Stage::Sustain) =>
            {
                self.stage = Stage::Release;
            }
            _ => {}
        }
    }

    pub(crate) fn clock_envelope(&mut self, kc: u8, fields: [u8; 4], tick: u32) {
        let [ar, d1r, d2r, rr] = fields;
        let ksr = kc >> (5 - (ar >> 6));
        let rate = match self.stage {
            Stage::Attack => effective_rate(ar & 31, ksr),
            Stage::Decay => effective_rate(d1r & 31, ksr),
            Stage::Sustain => effective_rate(d2r & 31, ksr),
            Stage::Release => (4 * (rr & 15) + 2 + ksr).min(63),
            Stage::Off => return,
        };
        let (increment, qualified) = cadence(rate, tick, self.stage == Stage::Attack);
        if !qualified {
            return;
        }
        match self.stage {
            Stage::Attack => self.attack(increment),
            Stage::Decay => {
                let threshold = match rr >> 4 {
                    15 => 992,
                    code => u16::from(code) * 32,
                };
                self.level = (self.level + increment).min(1023);
                if self.level >= threshold {
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain | Stage::Release => {
                self.level = (self.level + increment).min(1023);
                if self.level == 1023 {
                    self.stage = Stage::Off;
                }
            }
            Stage::Off => {}
        }
    }

    fn attack(&mut self, increment: u16) {
        let step = ((self.level + 1) * increment).div_ceil(16);
        self.level = self.level.saturating_sub(step);
        if self.level == 0 {
            self.stage = Stage::Decay;
        }
    }
}

fn effective_rate(field: u8, ksr: u8) -> u8 {
    if field == 0 {
        0
    } else {
        (2 * field + ksr).min(63)
    }
}

fn cadence(rate: u8, tick: u32, attack: bool) -> (u16, bool) {
    if rate == 0 {
        return (0, true);
    }
    let quarter = rate >> 2;
    let fraction = usize::from(rate & 3);
    let shift = 11_u8.saturating_sub(quarter);
    let index = (tick >> shift) & 7;
    let increment = match quarter {
        0..=11 => ([0xaa, 0xba, 0xee, 0xfe][fraction] >> index) & 1,
        12..=14 => {
            let bit = ([0x00, 0x88, 0xaa, 0xee][fraction] >> index) & 1;
            (1 + bit) << (quarter - 12)
        }
        _ if attack && rate >= 62 => 16,
        _ => 8,
    };
    (increment, tick & ((1 << shift) - 1) == 0)
}
