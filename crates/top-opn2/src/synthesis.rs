// SPDX-License-Identifier: MPL-2.0
use crate::tables::{EXP, LOG_SIN};
use crate::{Opn2, Variant};

// Missing PM terms are shifts of seven, which discard every bit of F.
const PM_SHIFTS: [[(u8, u8); 8]; 6] = [
    [(7, 7); 8],
    [
        (7, 7),
        (7, 7),
        (7, 7),
        (7, 7),
        (2, 7),
        (2, 7),
        (2, 7),
        (2, 7),
    ],
    [
        (7, 7),
        (7, 7),
        (7, 7),
        (2, 7),
        (2, 7),
        (2, 7),
        (1, 7),
        (1, 7),
    ],
    [
        (7, 7),
        (7, 7),
        (2, 7),
        (2, 7),
        (1, 7),
        (1, 7),
        (1, 2),
        (1, 2),
    ],
    [
        (7, 7),
        (7, 7),
        (2, 7),
        (1, 7),
        (1, 7),
        (1, 7),
        (1, 2),
        (0, 7),
    ],
    [
        (7, 7),
        (7, 7),
        (1, 7),
        (1, 2),
        (0, 7),
        (0, 7),
        (0, 2),
        (0, 1),
    ],
];
const CARRIERS: [u8; 8] = [8, 8, 8, 8, 12, 14, 14, 15];
const PHASE_MASK: u32 = (1 << 20) - 1;

/// Key code `4×BLOCK + note` from an 11-bit FNUM + 3-bit BLOCK pitch word,
/// note from unmodulated `FNUM >> 7`: 0 for 0–6, 1 for 7, 2 for 8, 3 for
/// 9–15. Used for detune, EG key scaling, and the CH3 special-pitch
/// selection. `hw-measured` die schedule (crate header, note 3).
pub(crate) fn key_code(pitch: u16) -> u8 {
    let note = match (pitch >> 7) & 15 {
        0..=6 => 0,
        7 => 1,
        8 => 2,
        _ => 3,
    };
    ((pitch >> 11).to_le_bytes()[0] << 2) | note
}

/// LFO phase-modulation offset. With `p = Q >> 2`, the column is `p & 7`
/// if p bit 3 is clear else `7 − (p & 7)` (forwards/backwards/forwards/
/// backwards over the four groups of eight p values); p bit 4 selects
/// subtraction. Let `F = FNUM >> 4` (seven bits); each cell adds truncated
/// `F >> a` and `F >> b` (a dash in the source table is an absent term,
/// encoded here as shifts of 7, which discard every bit of F), scales by
/// 2 for PMS 6 or 4 for PMS 7, then truncates right by two:
///
/// ```text
/// PMS    Col 0  1    2    3     4     5     6     7
/// 0      -      -    -    -     -     -     -     -
/// 1      -      -    -    -     2     2     2     2
/// 2      -      -    -    2     2     2     1     1
/// 3      -      -    2    2     1     1     1+2   1+2
/// 4      -      -    2    1     1     1     1+2   0
/// 5-7    -      -    1    1+2   0     0     0+2   0+1
/// ```
///
/// PMS 5–7 share one row below 5 in `PM_SHIFTS` except for the final
/// ×2/×4 scaling. `hw-measured` (crate header, note 4).
fn pm_offset(fnum: u16, pm: u8, pms: u8) -> u16 {
    let column = if pm & 8 == 0 { pm & 7 } else { 7 - (pm & 7) };
    let (a, b) = PM_SHIFTS[usize::from(pms.min(5))][usize::from(column)];
    let f = fnum >> 4;
    let amount = (((f >> a) + (f >> b)) << pms.saturating_sub(5)) >> 2;
    if pm & 16 == 0 {
        amount
    } else {
        amount.wrapping_neg()
    }
}

/// Phase increment (crate header, note 3): 12-bit `2×FNUM` plus the
/// signed PM offset, wrapped modulo 4096, shifted left by BLOCK then
/// right by two. Detune: DT magnitude 0 gives zero; magnitudes 1/2/3 use
/// bias 0/2/3. Key code clamped to 28 for detune only; `block = code >> 2`,
/// `note = code & 3`, `x = block + 9 + bias`; the mantissa by note and
/// x parity is:
///
/// ```text
/// x parity   note 0  1   2   3
/// even       16      17  19  20
/// odd        22      24  27  29
/// ```
///
/// Detune magnitude is that mantissa shifted right by `9 − floor(x/2)`;
/// DT bit 6 set subtracts, clear adds; wrap to 17 bits. Then multiply by
/// MUL (0 = half the value truncated down), keeping the low 20 bits
/// (shifts of unsigned magnitudes discard low bits). The current slot's
/// increment is computed at phase 5, after the phase-reset mask for
/// `c−4`; a phase reset zeroes the increment first, then clears phase.
fn phase_increment(pitch: u16, pm: u8, pms: u8, dt_mul: u8) -> u32 {
    let fnum = pitch & 0x7ff;
    let pm_frequency = (fnum * 2).wrapping_add(pm_offset(fnum, pm, pms)) & 0xfff;
    let base = (u32::from(pm_frequency) << (pitch >> 11)) >> 2;
    let code = key_code(pitch).min(28);
    let detune = match (dt_mul >> 4) & 3 {
        0 => 0,
        magnitude => {
            let bias = [0, 0, 2, 3][usize::from(magnitude)];
            let x = (code >> 2) + 9 + bias;
            let mantissas = [[16, 17, 19, 20], [22, 24, 27, 29]];
            mantissas[usize::from(x & 1)][usize::from(code & 3)] >> (9 - (x >> 1))
        }
    };
    let base = (if dt_mul & 0x40 == 0 {
        base + detune
    } else {
        base.wrapping_sub(detune)
    }) & 0x1ffff;
    let mul = u32::from(dt_mul & 15);
    if mul == 0 {
        base >> 1
    } else {
        (base * mul) & PHASE_MASK
    }
}

pub(super) const OUTPUT_CHANNELS: [usize; 6] = [1, 5, 3, 0, 4, 2];

impl Opn2 {
    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    /// Phase 7 LFO advance (crate header, note 4). Divider masks for
    /// `$22.2:0` 0–7 are 108, 77, 71, 67, 62, 44, 8, 5 — frames per Q step
    /// in steady state (a match consumed at slot 0 after the last divider
    /// increment at slot 23); NTSC wave rates per 128-step wave are 3.853,
    /// 5.405, 5.861, 6.211, 6.712, 9.458, 52.019, 83.230 Hz. With `$21.1`
    /// each match takes one of its increment slots, so a step takes
    /// mask+1 slots. AM/PM were latched at slot 0 before this update.
    #[inline(always)]
    pub(crate) fn advance_lfo(&mut self, slot: usize) {
        let s = &mut self.state;
        let mask = [108, 77, 71, 67, 62, 44, 8, 5][usize::from(s.lfo_reg & 7)];
        if s.divider & mask == mask {
            s.divider = 0;
            s.q = (s.q + 1) & 127;
        } else if slot == 23 || s.test21 & 2 != 0 {
            s.divider = s.divider.wrapping_add(1);
        }
        if s.lfo_reg & 8 == 0 {
            s.q = 0;
        }
    }

    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    /// Phase 7 pitch latch for the next slot's operator (crate header,
    /// note 9): CH3 split modes (`$27.7:6` ≠ 0) take special pitch for
    /// CH3's O1/O2/O3 at their slots (`slot/6` 0/1/2 = this channel's
    /// O1/O2/O3 consumers per the `$A8/$AC` pairs in the header) and normal
    /// pitch for O4; every other operator takes its channel's normal
    /// pitch. The selected frequency also supplies EG key scaling.
    #[inline(always)]
    pub(crate) fn latch_pitch(&mut self, slot: usize) {
        let s = &mut self.state;
        let channel = slot % 6;
        s.latched_pitch = if channel == 2 && s.timer_control >> 6 != 0 {
            match slot / 6 {
                0 => s.channels[1].special_pitch,
                1 => s.channels[0].special_pitch,
                2 => s.channels[2].special_pitch,
                _ => s.channels[2].pitch,
            }
        } else {
            s.channels[channel].pitch
        };
    }

    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    #[inline(always)]
    pub(crate) fn advance_phase<const FAST: bool>(&mut self, c: usize) {
        let s = &mut self.state;
        let mask = &mut s.operators[(c + 20) % 24];
        if mask.phase_reset {
            mask.increment = 0;
        }
        let step = &mut s.operators[(c + 19) % 24];
        if step.phase_reset || s.test21 & 8 != 0 {
            step.phase = 0;
        }
        step.phase = (step.phase + step.increment) & PHASE_MASK;
        let pms = s.channels[c % 6].pms;
        let dt_mul = s.operators[c].dt_mul;
        let key = u32::from(s.latched_pitch)
            | (u32::from(dt_mul) << 16)
            | (u32::from(pms) << 24)
            | (u32::from(s.pm) << 27);
        let entry = &mut self.increments[c];
        #[cfg(any(test, feature = "path-coverage"))]
        if FAST {
            self.hits[2 + usize::from(entry.0 == key)] += 1;
        }
        s.operators[c].increment = if FAST && entry.0 == key {
            entry.1
        } else {
            let value = phase_increment(s.latched_pitch, s.pm, pms, dt_mul);
            if FAST {
                *entry = (key, value);
            }
            value
        };
    }

    /// Operator result for `slot` (phase 4, generated with its phase
    /// before this slot's phase step): signed 14-bit. Angle is the upper
    /// ten bits of running phase plus signed modulation, wrapped modulo
    /// 1024; bit 9 is the sign, the quarter-wave index is the low eight
    /// bits or 255 minus them when bit 8 is set. ROM contents are
    /// reproduced for all 256 entries by `round(−256×log2(sin(π(2j+1)/1024)))`
    /// (`LOG_SIN`) and `round(1024×(2^(j/256)−1))` (EXP, the portion below
    /// the implicit leading 1024), generated by
    /// `tools/gen_opn2_tables.py`. L = quarter-wave + 4×effective EG
    /// attenuation clamped to 8191; magnitude `4×(1024+EXP[255−(L mod 256)])`
    /// shifted right by `floor(L/256)`, two's-complement negated for phase
    /// bit 9, bit 13 flipped first when the `$21.4` sign test is set; only
    /// the low 14 bits signed. A logically silent envelope may still emit
    /// very small values before DAC quantization. `hw-measured` die data.
    pub(crate) fn operator_output<const FAST: bool>(&mut self, slot: usize) {
        let op = &mut self.state.operators[slot];
        // The largest exponent mantissa is 8168. Shifting it by 13
        // or more yields zero at every angle. TEST can invert bit 13.
        let silent = op.attenuation >= 832 && self.state.test21 & 16 == 0;
        #[cfg(any(test, feature = "path-coverage"))]
        if FAST {
            self.hits[4 + usize::from(silent)] += 1;
        }
        if FAST && silent {
            op.result = 0;
            return;
        }
        let angle = (op.phase >> 10).to_le_bytes();
        let angle = u16::from_le_bytes([angle[0], angle[1]])
            .wrapping_add(u16::from_le_bytes(op.modulation.to_le_bytes()))
            & 1023;
        let index = angle.to_le_bytes()[0];
        let index = if angle & 256 == 0 { index } else { !index };
        let log = (LOG_SIN[usize::from(index)] + 4 * op.attenuation).min(8191);
        let mut magnitude =
            u32::from(4 * (1024 + EXP[usize::from(!log.to_le_bytes()[0])])) >> (log >> 8);
        if self.state.test21 & 16 != 0 {
            magnitude ^= 8192;
        }
        if angle & 512 != 0 {
            magnitude = magnitude.wrapping_neg();
        }
        let [low, high, ..] = magnitude.to_le_bytes();
        op.result = sign_extend(u16::from_le_bytes([low, high]), 14);
    }

    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    /// Phase 4 modulation preparation for operator `c+6`, using histories
    /// as they were before this slot's retirement (crate header, note 6).
    /// O1 uses self-feedback for all algorithms: sum of its two most
    /// recently retired signed results arithmetic-shifted by `(10−FB)`,
    /// zero when FB=0. "Direct" reads the result retiring at `c−6` this
    /// slot; "saved" reads stored O1/O2 history. Each non-O1 input sum is
    /// arithmetic-shifted right by one (zero with no source):
    ///
    /// ```text
    /// Alg  O3 input (first, after O1)   O2 input       O4 input              Carriers to DAC
    /// 0    saved O2                     direct O1      direct O3           O4
    /// 1    saved O2 + saved latest O1   zero           direct O3           O4
    /// 2    saved O2                     zero           direct O3 + saved O1 O4
    /// 3    zero                         direct O1      direct O3 + saved O2 O4
    /// 4    zero                         direct O1      direct O3           O2, O4
    /// 5    saved latest O1              direct O1      saved latest O1     O3, O2, O4
    /// 6    zero                         direct O1      zero                O3, O2, O4
    /// 7    zero                         zero           zero                O1, O3, O2, O4
    /// ```
    ///
    /// Histories update with the result retiring at `c−6` after routing.
    /// This schedule expresses history delays even with mid-frame register
    /// edits.
    #[inline(always)]
    pub(crate) fn route_modulation(&mut self, slot: usize) {
        let s = &mut self.state;
        let retiring = (slot + 18) % 24;
        let target = (slot + 6) % 24;
        let direct = s.operators[retiring].result;
        let ch = &mut s.channels[slot % 6];
        let [o1, previous_o1] = ch.feedback_history;
        let o2 = ch.saved_o2;
        let alg = ch.algorithm;
        s.operators[target].modulation = match target / 6 {
            0 if ch.feedback != 0 => (o1 + previous_o1) >> (10 - ch.feedback),
            1 => match alg {
                0 | 2 => o2 >> 1,
                1 => (o1 + o2) >> 1,
                5 => o1 >> 1,
                _ => 0,
            },
            2 if matches!(alg, 0 | 3..=6) => direct >> 1,
            3 => match alg {
                0 | 1 | 4 => direct >> 1,
                2 => (direct + o1) >> 1,
                3 => (direct + o2) >> 1,
                5 => o1 >> 1,
                _ => 0,
            },
            _ => 0,
        };
        match retiring / 6 {
            0 => ch.feedback_history = [direct, o1],
            2 => ch.saved_o2 = direct,
            _ => (),
        }
    }

    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    /// Phase 3 carrier accumulation for the operator retiring at this
    /// slot (crate header, note 6): at O1 retirement publish the previous
    /// accumulator and restart from zero; each carrier from the routing
    /// table's DAC column adds arithmetic `result >> 5`, saturating
    /// immediately into [−256,255] — accumulation order matters when a
    /// positive term follows a clamp. Under `$2C.5` (DAC test) suppress
    /// carrier input and accumulator clear, add 1 with saturation, and
    /// publish the prior accumulator (every slot).
    #[inline(always)]
    pub(crate) fn accumulate(&mut self, slot: usize) {
        let s = &mut self.state;
        let ch = &mut s.channels[slot % 6];
        let operator = slot / 6;
        let dac_test = s.test2c & 0x20 != 0;
        if dac_test || operator == 0 {
            ch.published = ch.accumulator;
        }
        if dac_test {
            ch.accumulator = (ch.accumulator + 1).min(255);
        } else {
            if operator == 0 {
                ch.accumulator = 0;
            }
            if CARRIERS[usize::from(ch.algorithm)] & (1 << operator) != 0 {
                ch.accumulator =
                    (ch.accumulator + (s.operators[slot].result >> 5)).clamp(-256, 255);
            }
        }
    }

    #[allow(clippy::inline_always)] // Fold slot coordinates into the pipeline.
    /// Phase 3 output pins (crate header, note 7). Six four-slot cells
    /// capture channel/pan at their first slot, before that slot's
    /// retirement: slots 0–3 CH2, 4–7 CH6 (PCM substitute when `$2B.7`,
    /// CH6 FM continues internally), 8–11 CH4, 12–15 CH1, 16–19 CH5,
    /// 20–23 CH3. The substituted PCM code gets the same +1/pedestal (and
    /// in the reference normalization the same ×3) as FM. YM3438 profile:
    /// signed code on the last three slots of each cell when panned on,
    /// else 0. YM2612 profile: code+1 on nonnegative codes in the last
    /// slot only, sign pedestal (−1 negative, +1 nonnegative) in other or
    /// masked slots, pin codes scaled ×3 — applying the pin transfer
    /// before the board filter (see the top-audio mixer). Under `$2C.5`
    /// every cell drives PCM in all four slots; the channel sample latch
    /// is not refreshed while set (pan still refreshes per cell). In the
    /// slot model the PCM substitution is computed live each slot before
    /// that slot's bus write commits — a candidate for exact mid-cell
    /// behaviour (U-0151). The diagnostic channel latch is the held value
    /// before this slot's capture, except in DAC test where the FC1004
    /// gate model updates it (divergence D6).
    #[inline(always)]
    pub(crate) fn output_pins(&mut self, slot: usize) -> [i16; 2] {
        let s = &mut self.state;
        let cell = slot / 4;
        let subslot = slot % 4;
        let dac_test = s.test2c & 0x20 != 0;
        s.diagnostic_channel = s.held;
        if subslot == 0 {
            let ch = s.channels[OUTPUT_CHANNELS[cell]];
            if !dac_test {
                s.held = ch.published;
            }
            s.pan = ch.pan;
        }
        let code = if dac_test || (cell == 1 && s.dac_enabled) {
            sign_extend(s.dac, 9)
        } else {
            s.held
        };
        match self.config.variant {
            Variant::Ym2612 => {
                let pedestal = if code < 0 { -1 } else { 1 };
                let driven = code + i16::from(code >= 0);
                [1, 2].map(|side| {
                    3 * if (subslot == 3 || dac_test) && s.pan & side != 0 {
                        driven
                    } else {
                        pedestal
                    }
                })
            }
            Variant::Ym3438 => [1, 2].map(|side| {
                if (subslot != 0 || dac_test) && s.pan & side != 0 {
                    code
                } else {
                    0
                }
            }),
        }
    }
}

fn sign_extend(bits: u16, width: u8) -> i16 {
    i16::from_le_bytes((bits << (16 - width)).to_le_bytes()) >> (16 - width)
}
