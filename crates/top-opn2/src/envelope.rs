// SPDX-License-Identifier: MPL-2.0
use crate::synthesis::key_code;
use crate::{EnvelopeStage, Opn2};

const FAST_PATTERN: [[u8; 4]; 4] = [[0, 0, 0, 0], [1, 0, 0, 0], [1, 0, 1, 0], [1, 1, 1, 0]];

impl Opn2 {
    /// Global EG rate clock and diagnostic serializers (phase 1). State:
    /// quotient modulo 3, 12-bit timer, carry out, scan index over the
    /// timer bits, and the first-set-bit latch, all reset to zero. Each
    /// slot advances the scan. At slot 1, before changing the quotient, a
    /// quotient of 2 first saves `first_index+1` (0 if none seen) as the
    /// rate shift and the timer's low two bits as the fast-rate pattern
    /// index; then the quotient advances, the scan resets and rearms, and
    /// the stored carry is added to the timer (addend forced to 1 when the
    /// new quotient is 2). At slot 13 the scan resets/rearms and the carry
    /// is added again. Both additions retain 12 bits and latch carry out.
    /// Test bits can clear the scanned bit (`$21.5`) or inject a 1
    /// (`$2C.6`). Serializers snapshot at slot 2 (phase bits 9:0 of slot
    /// 21, last effective EG bits 9:0 of slot 0) and shift right at the
    /// beginning of each other slot. Die schedule, `hw-measured`.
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

    /// Phase 6 rate-input preparation for operator `slot`, latched for use
    /// at the next slot's ADSR phase. The per-slot rate input selects the
    /// current EG state, except a real key rising edge or a held key with
    /// an SSG repeat selects attack. Base rates: AR, DR, SR, `2×RR+1`. With
    /// `r = min(63, 2×base + (key_code >> (3−KS)))`, instant attack is
    /// `r >= 62`; base zero acquires no movement through KS. Exponent i is
    /// zero outside quotient 2 or with zero base. For r<48:
    /// `(floor(r/4)+rate_shift) mod 16` gives 1 for 12, bit 1 of r for 13,
    /// bit 0 of r for 14, else 0. For r≥48: `min(4, floor(r/4)−11+extra)`,
    /// extra from this matrix (rows r mod 4, columns pattern index 0–3):
    ///
    /// ```text
    /// r mod 4   0  1  2  3
    /// 0         0  0  0  0
    /// 1         1  0  0  0
    /// 2         1  0  1  0
    /// 3         1  1  1  0
    /// ```
    ///
    /// AM contribution (AM gate `$60.7`, AMS shift 7/3/1/0) is prepared
    /// here; TL/SL pipeline two stages (raw ADSR uses two-slot-old, output
    /// one-slot-old). SL 15 pipelines as code 31 while its raw target is
    /// 992 (crate header, note 5).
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

    /// Phase 6 SSG-EG flags for operator `slot`, latched for the ADSR
    /// update two slots later (including the enable bit itself: a `$90`
    /// write landing at the end of this slot is not seen by that update —
    /// crate header, note 5). Boundary is raw-E bit 9, sampled each visit;
    /// direction X starts false; inversion is X XOR attack polarity when
    /// enabled and effectively keyed on; disable or an effectively-off key
    /// clears X and removes inversion; codes 0–7 leave all SSG controls
    /// off. Sustained-key-on shapes (`hw-measured` die schedule):
    ///
    /// ```text
    /// Code  Post-attack motion  On E>=512                              Hold latch (key high)
    /// 8     0 toward 512        Repeat attack, restart phase, X same   Clear
    /// 9     0 toward 512        Hold, X same (off rule forces 1023)    Clear
    /// A     0 toward 512        Repeat attack, toggle X, keep phase    Clear
    /// B     0 toward 512        Hold, force X=true                     Set
    /// C     512 toward 0        Repeat attack, restart phase, X same   Clear
    /// D     512 toward 0        Hold, X same                           Set
    /// E     512 toward 0        Repeat attack, toggle X, keep phase    Clear
    /// F     512 toward 0        Hold, force X=true (off rule -> 1023)  Clear
    /// ```
    ///
    /// Hold-up prevents the raw off override and can retain an overshoot
    /// of 512 (raw 516 inverted becomes 1020). The boundary is
    /// level-sensitive, not one-shot; preserve latches across a live SSG
    /// code change. SSG can restart the envelope independently of a phase
    /// restart, and a repeat with the old effective key high counts as a
    /// start for the envelope but not as a phase reset unless the restart
    /// flag is set.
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

    /// Phase 6 effective attenuation for operator `slot`: EG output is E,
    /// or `(512−E) mod 1024` under SSG inversion; `$21.5` forces the EG
    /// term to zero. Then add AM and one-slot-old TL×8 and clamp to 1023.
    /// In the die-derived model the TL addition is omitted for CH3 while
    /// CSM mode is selected, because that model folds TL into the raw
    /// level on the CSM marker (`update_envelope`); whether a discrete
    /// part does the same is U-0152 — do not drop the key-flag OR either way.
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

    /// Phase 6 raw ADSR update for operator `slot` (using the SSG latches
    /// and two-slot-old TL/SL from that operator's own slot two visits
    /// ago). Start is a real rising edge or an SSG repeat with the old
    /// effective key high; the phase-reset request is the real rising edge
    /// OR the SSG phase-restart flag. A falling edge first transfers the
    /// current SSG-transformed attenuation into E for release. Off test:
    /// E≥1008 for linear EG, E≥512 with SSG enabled. Transitions:
    ///
    /// ```text
    /// Condition                 Result
    /// Start, instant rate       E=0, attack
    /// Start, lower rate         Attack from current E; attack step this slot only if already
    ///                           in attack, E nonzero, sampled key on, i nonzero
    /// Attack, no start          E=0 -> decay; else attack step if i nonzero, below instant, key on
    /// Decay, no start           E>>4 == 2x mapped SL code (15 -> 31) -> sustain; else linear step
    ///                           if below off threshold
    /// Sustain/release, no start Linear step if below off threshold
    /// ```
    ///
    /// Attack step `floor(−(E+1) × 2^i / 32)` (before wrap); linear step 0
    /// for i=0 else `2^(i−1)`, multiplied by four under SSG including in
    /// release. Without a start a sampled key of zero forces release after
    /// state selection. CSM injection ORs TL×8 into the next raw level
    /// before the step, including when the manual key is already high.
    /// Without a start, old state outside attack, off test true and the
    /// SSG hold-up latch clear, E is forced to 1023 in release. A live
    /// change to instant (rate ≥62) during attack does not force E to
    /// zero: it suppresses the attack step so the level stalls until the
    /// rate falls below instant or the key falls (`hw-measured`, one
    /// PAL MD1600; the die model does the same).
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
