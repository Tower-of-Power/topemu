// SPDX-License-Identifier: MPL-2.0
use crate::synthesis::key_code;
use crate::{EnvelopeStage, Opn2};

const FAST_PATTERN: [[u8; 4]; 4] = [[0, 0, 0, 0], [1, 0, 0, 0], [1, 0, 1, 0], [1, 1, 1, 0]];

impl Opn2 {
    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    #[inline(always)]
    pub(crate) fn advance_envelope_clock(&mut self, slot: usize) {
        let s = &mut self.state;
        if slot == 2 {
            s.phase_serial = s.operators[21].phase & 1023;
            s.eg_serial = s.operators[0].attenuation;
        } else {
            s.phase_serial >>= 1;
            s.eg_serial >>= 1;
        }
        let eg = &mut s.eg;
        if matches!(slot, 1 | 13) {
            let mut addend = eg.carry;
            if slot == 1 {
                if eg.quotient == 2 {
                    eg.rate_shift = eg.first;
                    eg.pattern = eg.timer.to_le_bytes()[0] & 3;
                }
                eg.quotient = (eg.quotient + 1) % 3;
                addend |= eg.quotient == 2;
            }
            eg.scan = 0;
            eg.first = 0;
            let timer = eg.timer + u16::from(addend);
            eg.timer = timer & 0xfff;
            eg.carry = timer & 0x1000 != 0;
        } else {
            eg.scan = eg.scan.saturating_add(1);
        }
        let bit = (eg.timer >> (eg.scan & 15)) & 1 != 0;
        let external = s.test2c & 0xc0 == 0x40 && s.test_input;
        if eg.first == 0 && ((bit && s.test21 & 0x20 == 0) || external) {
            eg.first = eg.scan + 1;
        }
    }

    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    #[inline(always)]
    pub(crate) fn prepare_envelope(&mut self, slot: usize) {
        let s = &mut self.state;
        let eg = &mut s.eg;
        eg.instant = eg.rate >= 62;
        eg.exponent = if eg.quotient != 2 || eg.base == 0 {
            0
        } else if eg.rate < 48 {
            match ((eg.rate >> 2) + eg.rate_shift) & 15 {
                12 => 1,
                13 => (eg.rate >> 1) & 1,
                14 => eg.rate & 1,
                _ => 0,
            }
        } else {
            let extra = FAST_PATTERN[usize::from(eg.rate & 3)][usize::from(eg.pattern)];
            ((eg.rate >> 2) - 11 + extra).min(4)
        };

        let op = &s.operators[slot];
        let stage = if (op.ssg_repeat && op.key) || (op.sampled_key && !op.key) {
            EnvelopeStage::Attack
        } else {
            op.stage
        };
        eg.base = match stage {
            EnvelopeStage::Attack => op.ks_ar & 31,
            EnvelopeStage::Decay => op.am_dr & 31,
            EnvelopeStage::Sustain => op.sr,
            EnvelopeStage::Release => 2 * (op.sl_rr & 15) + 1,
        };
        let scaling = key_code(s.latched_pitch) >> (3 - (op.ks_ar >> 6));
        eg.rate = (2 * eg.base + scaling).min(63);
        eg.am = if op.am_dr & 0x80 != 0 {
            u16::from(s.am >> [7, 3, 1, 0][usize::from(s.channels[slot % 6].ams)])
        } else {
            0
        };
        eg.tl = [op.tl, eg.tl[0]];
        let sl = op.sl_rr >> 4;
        eg.sl = [if sl == 15 { 31 } else { sl }, eg.sl[0]];
    }

    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    #[inline(always)]
    pub(crate) fn update_ssg(&mut self, slot: usize) {
        let op = &mut self.state.operators[slot];
        let enabled = op.ssg & 8 != 0;
        op.ssg_enabled = enabled;
        let boundary = enabled && op.level & 512 != 0;
        let alternate = op.ssg & 2 != 0;
        let hold = op.ssg & 1 != 0;
        op.ssg_repeat = boundary && !hold;
        op.ssg_restart = boundary && !hold && !alternate;
        op.ssg_hold = enabled && op.sampled_key && matches!(op.ssg, 0xb | 0xd);
        if !enabled || !op.key {
            op.ssg_direction = false;
        } else if boundary && alternate {
            op.ssg_direction = hold || !op.ssg_direction;
        }
        op.ssg_invert = enabled && op.key && (op.ssg_direction ^ (op.ssg & 4 != 0));
    }

    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    #[inline(always)]
    pub(crate) fn envelope_output(&mut self, slot: usize) {
        let s = &mut self.state;
        let op = &mut s.operators[slot];
        let raw = if s.test21 & 0x20 != 0 {
            0
        } else {
            ssg_level(op.level, op.ssg_invert)
        };
        let tl = if slot % 6 == 2 && s.timer_control >> 6 == 2 {
            0
        } else {
            u16::from(s.eg.tl[0]) * 8
        };
        op.attenuation = (raw + s.eg.am + tl).min(1023);
    }

    pub(crate) fn update_envelope<const FAST: bool>(&mut self, slot: usize) {
        let s = &mut self.state;
        let eg = &mut s.eg;
        eg.increment_indicator = eg.exponent != 0;
        let op = &mut s.operators[slot];
        let released =
            op.stage == EnvelopeStage::Release && op.level == 1023 && !op.sampled_key && !op.key;
        #[cfg(any(test, feature = "path-coverage"))]
        if FAST {
            self.hits[6 + usize::from(released)] += 1;
        }
        if FAST && released {
            op.phase_reset = op.ssg_restart;
            return;
        }
        let on = op.sampled_key;
        let rise = on && !op.key;
        let start = rise || (op.key && op.ssg_repeat);
        op.phase_reset = rise || op.ssg_restart;
        let ssg = op.ssg_enabled;
        let raw = op.level;
        let mut next = if op.key && !on {
            ssg_level(raw, op.ssg_invert)
        } else {
            raw
        };
        let off = next >= if ssg { 512 } else { 1008 };

        let mut stage = op.stage;
        let mut step = 0;
        if start && eg.instant {
            next = 0;
            stage = EnvelopeStage::Attack;
        } else if start || stage == EnvelopeStage::Attack {
            if start {
                stage = EnvelopeStage::Attack;
            } else if next == 0 {
                stage = EnvelopeStage::Decay;
            }
            if op.stage == EnvelopeStage::Attack
                && next != 0
                && on
                && eg.exponent != 0
                && !eg.instant
            {
                step = (!(i16::from_le_bytes(next.to_le_bytes())) << eg.exponent) >> 5;
            }
        } else if stage == EnvelopeStage::Decay && next >> 4 == u16::from(eg.sl[1]) * 2 {
            stage = EnvelopeStage::Sustain;
        } else if !off && eg.exponent != 0 {
            step = (1 << (eg.exponent - 1)) * if ssg { 4 } else { 1 };
        }

        if !start && !on {
            stage = EnvelopeStage::Release;
        }
        if op.csm {
            next |= u16::from(eg.tl[1]) * 8;
        }
        if !start && op.stage != EnvelopeStage::Attack && off && !op.ssg_hold {
            next = 1023;
            stage = EnvelopeStage::Release;
        }
        op.level = next.wrapping_add_signed(step) & 1023;
        op.stage = stage;
        op.key = on;
    }
}

fn ssg_level(level: u16, inverted: bool) -> u16 {
    if inverted {
        512_u16.wrapping_sub(level) & 1023
    } else {
        level
    }
}
