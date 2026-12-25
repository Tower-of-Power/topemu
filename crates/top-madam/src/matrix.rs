// SPDX-License-Identifier: MPL-2.0
//! MADAM Matrix engine (`0x0600..=0x07FC`, `I-MADAM-CEL4`, `#654`): signed
//! 32×32 → 64-bit accumulator MAC, `4x4`, `3x3`, `3x3` with `N/Z` perspective
//! scaling, `4x1`, four `1x1` products, CCB corner-delta step conversions
//! (ops `8` and `9`), Q16.16 short divide (op `C`), `BIGNUM` saturation clamp,
//! double-buffered vector banking, and deterministic resumable timing
//! (`crates/top-madam/src/lib.rs` note 11, `U-1035`, `U-1036`).

use top_state::Pod;

use crate::Madam;
use crate::state::{MATRIX_STATUS_MASK, MadamState};

/// Positive `BIGNUM` clamp saturation limit (`0x7FFF_FFFF`, spec note 11).
pub const MATRIX_BIGNUM_POS: u32 = 0x7FFF_FFFF;
/// Negative `BIGNUM` clamp saturation limit (`0x8000_0001`, spec note 11).
pub const MATRIX_BIGNUM_NEG: u32 = 0x8000_0001;
/// Upper bound in 25 MHz B-ticks on `matrix_ready_at - cut` (`24 + 3` max op + margin).
pub const MAX_MATRIX_DELAY_B_TICKS: u64 = 32;

const BIGNUM_POS_I128: i128 = 0x7FFF_FFFF;
const BIGNUM_NEG_I128: i128 = -0x7FFF_FFFF;
const I32_MAX_I128: i128 = 0x7FFF_FFFF;
const I32_MIN_I128: i128 = -0x8000_0000;

/// MADAM matrix control (`0x07F0` set / `0x07F4` clear) bit masks.
pub mod matrix_ctrl {
    /// Bits `[1:0]`: accumulator delay (`01` at cold reset on Green).
    pub const DELAY_MASK: u32 = 0x03;
    /// Bit 2: early-busy selection (`Status[0]` tracks early busy when set).
    pub const EARLY_BUSY: u32 = 1 << 2;
    /// Bit 3: math ownership flag.
    pub const MATH_OWN: u32 = 1 << 3;
    /// Bit 4: logical B0 physical bank selector (`0` = bank 0, `1` = bank 1).
    pub const BANK: u32 = 1 << 4;
    /// Bit 5: signed divide select (`1` = signed, `0` = unsigned for all divides).
    pub const SIGNED_DIV: u32 = 1 << 5;
    /// Bit 6: `BIGNUM` clamp enable (`0x7FFF_FFFF` / `0x8000_0001`).
    pub const BIGNUM_EN: u32 = 1 << 6;
}

/// MADAM matrix status (`0x07F8`) bit masks.
pub mod matrix_status {
    /// Bit 0: selected busy flag (early busy when `EARLY_BUSY` is set, else actual busy).
    pub const SELECTED_BUSY: u32 = 1 << 0;
    /// Bit 1: actual busy flag (remains set until result commit).
    pub const ACTUAL_BUSY: u32 = 1 << 1;
    /// Bit 2: arithmetic overflow / saturation latched by the completed operation.
    pub const OVERFLOW: u32 = 1 << 2;
    /// Bit 3: divide-by-zero latched by the completed operation.
    pub const DIV_ZERO: u32 = 1 << 3;
    /// Shift of `[7:4]`: active or most recently executed operation nibble.
    pub const OP_SHIFT: u32 = 4;
}

/// MADAM matrix trigger (`0x07FC`) operation codes (`[3:0]`).
pub mod matrix_op {
    /// `0x0`: Swap active vector bank (`BANK ^= 1`).
    pub const SWAP: u32 = 0x0;
    /// `0x1`: `4x4` matrix-vector multiply-accumulate (`Q16.16` + `Q32.32` low word).
    pub const MAC_4X4: u32 = 0x1;
    /// `0x2`: `3x3` matrix-vector multiply-accumulate (`Q16.16`).
    pub const MAC_3X3: u32 = 0x2;
    /// `0x3`: `3x3` multiply-accumulate with `N/Z` perspective scaling.
    pub const MAC_3X3_NZ: u32 = 0x3;
    /// `0x4`: `4x1` dot product (`Q16.16` and full `Q32.32` high:low).
    pub const MAC_4X1: u32 = 0x4;
    /// `0x5`: Four independent `1x1` products (`Q16.16` + `Q32.32` low word).
    pub const MUL_1X1X4: u32 = 0x5;
    /// `0x8`: Corner-delta to CCB step conversion using dimensions (`W`, `H`).
    pub const CCB_CONV: u32 = 0x8;
    /// `0x9`: Pre-divided corner-delta to CCB step conversion using reciprocals (`1/W`, `1/H`).
    pub const CCB_CONV_PREDIV: u32 = 0x9;
    /// `0xC`: Short divide (Q16.48 numerator, Q16.16 divisor and quotient).
    pub const SHORT_DIV: u32 = 0xC;
    /// `0xD`: Long divide (absent on stock silicon; completes cleanly as no-op).
    pub const LONG_DIV: u32 = 0xD;
}

/// Resumable execution phase of MADAM's matrix engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum MatrixPhase {
    /// No matrix operation in flight (`ACTUAL_BUSY == 0`, `SELECTED_BUSY == 0`).
    Idle = 0,
    /// Matrix operation executing (`ACTUAL_BUSY == 1`, `SELECTED_BUSY == 1`).
    Running = 1,
    /// Early-busy window elapsed, awaiting final commit at `matrix_ready_at`.
    Finishing = 2,
}

/// Passive, side-effect-free inspection view of MADAM's matrix engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatrixSnapshot {
    pub phase: MatrixPhase,
    pub ctrl: u32,
    pub status: u32,
    pub early_at: u64,
    pub ready_at: u64,
    pub pending_bank: u8,
}

struct MatrixOpResult {
    ccb_in: [u32; 3],
    out_mask: u8,
    ext_mask: u8,
    out: [u32; 4],
    ext: [u32; 4],
    overflow: bool,
    div_zero: bool,
}

impl MatrixOpResult {
    const fn empty() -> Self {
        Self {
            ccb_in: [0; 3],
            out_mask: 0,
            ext_mask: 0,
            out: [0; 4],
            ext: [0; 4],
            overflow: false,
            div_zero: false,
        }
    }
}

impl MadamState {
    /// Current matrix engine execution phase.
    #[must_use]
    pub const fn matrix_phase(&self) -> MatrixPhase {
        self.matrix_phase
    }

    /// Tick when early-busy clears for the in-flight matrix operation, or `0` when idle.
    #[must_use]
    pub const fn matrix_early_at(&self) -> u64 {
        self.matrix_early_at
    }

    /// Tick when the in-flight matrix operation commits its results, or `0` when idle.
    #[must_use]
    pub const fn matrix_ready_at(&self) -> u64 {
        self.matrix_ready_at
    }

    #[must_use]
    pub(crate) const fn valid_matrix(&self) -> bool {
        if self.matrix_pending_bank > 1
            || (self.matrix_pending_status & !MATRIX_STATUS_MASK) != 0
            || (self.matrix_pending_status & 0x03) != 0
            || (!is_ccb_conversion(self.matrix_pending_status >> matrix_status::OP_SHIFT)
                && (self.matrix_pending_ccb_in[0]
                    | self.matrix_pending_ccb_in[1]
                    | self.matrix_pending_ccb_in[2])
                    != 0)
            || (self.matrix_pending_out_mask & !0x0F) != 0
            || (self.matrix_pending_ext_mask & !0x0F) != 0
        {
            return false;
        }
        let mut idx = 0usize;
        while idx < 4 {
            let bit = 1u8 << idx;
            if (self.matrix_pending_out_mask & bit) == 0 && self.matrix_pending_out[idx] != 0 {
                return false;
            }
            if (self.matrix_pending_ext_mask & bit) == 0 && self.matrix_pending_ext[idx] != 0 {
                return false;
            }
            idx += 1;
        }
        match self.matrix_phase {
            MatrixPhase::Idle => {
                self.matrix_early_at == 0
                    && self.matrix_ready_at == 0
                    && self.matrix_pending_bank == 0
                    && self.matrix_pending_status == 0
                    && self.matrix_pending_out_mask == 0
                    && self.matrix_pending_ext_mask == 0
                    && self.matrix_status.trailing_zeros() >= 2
            }
            MatrixPhase::Running => {
                self.matrix_early_at != u64::MAX
                    && self.matrix_ready_at != u64::MAX
                    && self.matrix_early_at <= self.matrix_ready_at
                    && (self.matrix_status & 0x03) == 0x03
            }
            MatrixPhase::Finishing => {
                let want_selected = (self.matrix_ctrl & matrix_ctrl::EARLY_BUSY) == 0;
                let got_selected = (self.matrix_status & matrix_status::SELECTED_BUSY) != 0;
                self.matrix_early_at != u64::MAX
                    && self.matrix_ready_at != u64::MAX
                    && self.matrix_early_at < self.matrix_ready_at
                    && (self.matrix_status & matrix_status::ACTUAL_BUSY) != 0
                    && got_selected == want_selected
            }
        }
    }
}

impl Madam {
    /// Passive, side-effect-free view of MADAM's matrix engine state.
    #[must_use]
    pub const fn peek_matrix_state(&self) -> MatrixSnapshot {
        let s = &self.state;
        MatrixSnapshot {
            phase: s.matrix_phase,
            ctrl: s.matrix_ctrl,
            status: s.matrix_status,
            early_at: s.matrix_early_at,
            ready_at: s.matrix_ready_at,
            pending_bank: s.matrix_pending_bank,
        }
    }

    /// Reports whether the matrix engine currently has an operation in flight.
    #[must_use]
    pub const fn matrix_busy(&self) -> bool {
        !matches!(self.state.matrix_phase, MatrixPhase::Idle)
    }

    /// Next scheduled reference tick where the matrix engine transitions state
    /// (`early_at` or `ready_at`), or `None` when idle.
    #[must_use]
    pub const fn next_matrix_edge(&self) -> Option<u64> {
        match self.state.matrix_phase {
            MatrixPhase::Idle => None,
            MatrixPhase::Running => Some(self.state.matrix_early_at),
            MatrixPhase::Finishing => Some(self.state.matrix_ready_at),
        }
    }

    /// Synchronizes `Status[0]` (`SELECTED_BUSY`) after a `0x07F0`/`0x07F4` write
    /// toggles `EARLY_BUSY` while a matrix operation is in `MatrixPhase::Finishing`.
    pub(crate) fn sync_matrix_early_busy(&mut self) {
        if self.state.matrix_phase == MatrixPhase::Finishing {
            if (self.state.matrix_ctrl & matrix_ctrl::EARLY_BUSY) != 0 {
                self.state.matrix_status &= !matrix_status::SELECTED_BUSY;
            } else {
                self.state.matrix_status |= matrix_status::SELECTED_BUSY;
            }
        }
    }

    /// Cancels in-flight matrix execution on software reset while preserving
    /// matrix stack memory and control register (`board.rs` note 8).
    pub(crate) fn reset_matrix_for_soft_reset(&mut self) {
        self.clear_matrix_pending();
        self.state.matrix_status &= !(matrix_status::SELECTED_BUSY | matrix_status::ACTUAL_BUSY);
    }

    /// Executes a `0x07FC` matrix trigger synchronously (zero latency), used by
    /// raw clock-free [`Madam::write_word`] callers.
    pub(crate) fn trigger_matrix_sync(&mut self, value: u32) {
        let op = value & 0x0F;
        if let Some(bank) = self.start_matrix(op) {
            let result = self.compute_matrix_op(op, bank);
            self.apply_matrix_result(bank, op, &result);
        }
    }

    /// Launches a timed `0x07FC` matrix operation at reference tick `at`,
    /// staging outputs in `MadamState` until [`Madam::advance_matrix`] commits
    /// them at `ready_at` (ADR-0026 Step 4).
    pub fn trigger_matrix_at(&mut self, value: u32, at: u64, bus_period: u64) {
        let op = value & 0x0F;
        let Some(bank) = self.start_matrix(op) else {
            return;
        };
        let result = self.compute_matrix_op(op, bank);
        let (early_b, total_b) = op_latency_b_ticks(op, self.state.matrix_ctrl);
        let ready_at = at.saturating_add(total_b.saturating_mul(bus_period));
        let early_at = at.saturating_add(early_b.saturating_mul(bus_period));
        if ready_at == u64::MAX || early_at == u64::MAX || bus_period == 0 {
            self.apply_matrix_result(bank, op, &result);
            return;
        }

        self.state.matrix_phase = MatrixPhase::Running;
        self.state.matrix_early_at = early_at;
        self.state.matrix_ready_at = ready_at;
        self.state.matrix_pending_bank = bank;
        self.state.matrix_pending_status = settled_status(op, result.overflow, result.div_zero);
        self.state.matrix_pending_out_mask = result.out_mask;
        self.state.matrix_pending_ext_mask = result.ext_mask;
        self.state.matrix_pending_ccb_in = result.ccb_in;
        self.state.matrix_pending_out = result.out;
        self.state.matrix_pending_ext = result.ext;
        self.state.matrix_status = ((op << matrix_status::OP_SHIFT)
            | matrix_status::SELECTED_BUSY
            | matrix_status::ACTUAL_BUSY)
            & MATRIX_STATUS_MASK;
    }

    /// Advances an in-flight matrix operation through its `early_at` and
    /// `ready_at` edges due at or before `at`.
    ///
    /// Returns `true` if a matrix operation committed its results at this call.
    pub fn advance_matrix(&mut self, at: u64) -> bool {
        match self.state.matrix_phase {
            MatrixPhase::Idle => false,
            MatrixPhase::Running => {
                if at >= self.state.matrix_ready_at {
                    self.commit_matrix_pending();
                    true
                } else if at >= self.state.matrix_early_at
                    && self.state.matrix_early_at < self.state.matrix_ready_at
                {
                    self.state.matrix_phase = MatrixPhase::Finishing;
                    self.sync_matrix_early_busy();
                    false
                } else {
                    false
                }
            }
            MatrixPhase::Finishing => {
                if at >= self.state.matrix_ready_at {
                    self.commit_matrix_pending();
                    true
                } else {
                    false
                }
            }
        }
    }

    fn start_matrix(&mut self, op: u32) -> Option<u8> {
        if self.state.matrix_phase != MatrixPhase::Idle {
            self.commit_matrix_pending();
        }
        let bank = cpu_bank(self.state.matrix_ctrl);
        self.state.matrix_ctrl ^= matrix_ctrl::BANK;
        if matches!(op, 1..=5 | 8 | 9 | 0xC) {
            Some(bank)
        } else {
            self.state.matrix_status = settled_status(op, false, false);
            None
        }
    }

    fn apply_matrix_result(&mut self, bank: u8, op: u32, result: &MatrixOpResult) {
        if is_ccb_conversion(op) {
            let base = bank_in_base(bank);
            let [inv_hw, hdx, hdy] = result.ccb_in;
            self.state.matrix_stack[base] = inv_hw;
            self.state.matrix_stack[base + 2..base + 4].copy_from_slice(&[hdx, hdy]);
        }
        let out_base = bank_out_base(bank);
        let ext_base = bank_ext_base(bank);
        for idx in 0..4usize {
            let bit = 1u8 << idx;
            if (result.out_mask & bit) != 0 {
                self.state.matrix_stack[out_base + idx] = result.out[idx];
            }
            if (result.ext_mask & bit) != 0 {
                self.state.matrix_stack[ext_base + idx] = result.ext[idx];
            }
        }
        self.state.matrix_status = settled_status(op, result.overflow, result.div_zero);
    }

    fn commit_matrix_pending(&mut self) {
        let status = self.state.matrix_pending_status;
        let result = MatrixOpResult {
            ccb_in: self.state.matrix_pending_ccb_in,
            out_mask: self.state.matrix_pending_out_mask,
            ext_mask: self.state.matrix_pending_ext_mask,
            out: self.state.matrix_pending_out,
            ext: self.state.matrix_pending_ext,
            overflow: status & matrix_status::OVERFLOW != 0,
            div_zero: status & matrix_status::DIV_ZERO != 0,
        };
        self.apply_matrix_result(
            self.state.matrix_pending_bank,
            status >> matrix_status::OP_SHIFT,
            &result,
        );
        self.clear_matrix_pending();
    }

    fn clear_matrix_pending(&mut self) {
        self.state.matrix_phase = MatrixPhase::Idle;
        self.state.matrix_early_at = 0;
        self.state.matrix_ready_at = 0;
        self.state.matrix_pending_bank = 0;
        self.state.matrix_pending_status = 0;
        self.state.matrix_pending_out_mask = 0;
        self.state.matrix_pending_ext_mask = 0;
        self.state.matrix_pending_ccb_in = [0; 3];
        self.state.matrix_pending_out = [0; 4];
        self.state.matrix_pending_ext = [0; 4];
    }

    fn compute_matrix_op(&self, op: u32, bank: u8) -> MatrixOpResult {
        let stack = &self.state.matrix_stack;
        let in_base = bank_in_base(bank);
        let ext_base = bank_ext_base(bank);
        let vec_in = [
            stack[in_base],
            stack[in_base + 1],
            stack[in_base + 2],
            stack[in_base + 3],
        ];
        let ext_in = [
            stack[ext_base],
            stack[ext_base + 1],
            stack[ext_base + 2],
            stack[ext_base + 3],
        ];
        let out_base = bank_out_base(bank);
        let bignum = (self.state.matrix_ctrl & matrix_ctrl::BIGNUM_EN) != 0;
        let divider = Divider {
            numerator: (u64::from(ext_in[0]) << 32) | u64::from(ext_in[1]),
            signed: (self.state.matrix_ctrl & matrix_ctrl::SIGNED_DIV) != 0,
            bignum,
        };

        match op {
            matrix_op::MAC_4X4 => eval_mac_4x4(stack, vec_in, bignum),
            matrix_op::MAC_3X3 => eval_mac_3x3(stack, vec_in, bignum),
            matrix_op::MAC_3X3_NZ => eval_mac_3x3_nz(stack, vec_in, &divider),
            matrix_op::MAC_4X1 => eval_mac_4x1(stack, vec_in, bignum),
            matrix_op::MUL_1X1X4 => eval_mul_1x1x4(stack, vec_in, bignum),
            matrix_op::CCB_CONV | matrix_op::CCB_CONV_PREDIV => eval_ccb_conv(
                op,
                vec_in,
                [
                    stack[out_base],
                    stack[out_base + 1],
                    stack[out_base + 2],
                    stack[out_base + 3],
                ],
                [ext_in[2], ext_in[3]],
                &divider,
            ),
            matrix_op::SHORT_DIV => {
                let mut result = MatrixOpResult::empty();
                result.ext_mask = 0x04;
                result.ext[2] = divider.divide(vec_in[0], &mut result);
                result
            }
            _ => MatrixOpResult::empty(),
        }
    }
}

fn eval_mac_4x4(stack: &[u32; 40], vec_in: [u32; 4], bignum: bool) -> MatrixOpResult {
    let mut res = MatrixOpResult {
        ccb_in: [0; 3],
        out_mask: 0x0F,
        ext_mask: 0x0F,
        out: [0; 4],
        ext: [0; 4],
        overflow: false,
        div_zero: false,
    };
    for row in 0..4usize {
        let mut acc = 0i128;
        for col in 0..4usize {
            let coeff = i128::from(i32_from_bits(stack[row * 4 + col]));
            let comp = i128::from(i32_from_bits(vec_in[col]));
            acc += coeff * comp;
        }
        let (q16, acc_64, ovf) = narrow_acc_to_q32_and_q16(acc, bignum);
        let (_, lo) = high_low_u32_i64(acc_64);
        res.out[row] = q16;
        res.ext[row] = lo;
        res.overflow |= ovf;
    }
    res
}

fn eval_mac_3x3(stack: &[u32; 40], vec_in: [u32; 4], bignum: bool) -> MatrixOpResult {
    let mut res = MatrixOpResult {
        ccb_in: [0; 3],
        out_mask: 0x07,
        ext_mask: 0,
        out: [0; 4],
        ext: [0; 4],
        overflow: false,
        div_zero: false,
    };
    for row in 0..3usize {
        let mut acc = 0i128;
        for col in 0..3usize {
            let coeff = i128::from(i32_from_bits(stack[row * 4 + col]));
            let comp = i128::from(i32_from_bits(vec_in[col]));
            acc += coeff * comp;
        }
        let (q16, ovf) = narrow_signed_q16(acc >> 16, bignum);
        res.out[row] = q16;
        res.overflow |= ovf;
    }
    res
}

fn eval_mac_3x3_nz(stack: &[u32; 40], vec_in: [u32; 4], divider: &Divider) -> MatrixOpResult {
    let mut result = eval_mac_3x3(stack, vec_in, divider.bignum);
    let scale = divider.divide(result.out[2], &mut result);
    result.ext_mask = 0x04;
    result.ext[2] = scale;
    result.out[0] = multiply_q16(result.out[0], scale, divider.bignum, &mut result.overflow);
    result.out[1] = multiply_q16(result.out[1], scale, divider.bignum, &mut result.overflow);
    result
}

fn eval_mac_4x1(stack: &[u32; 40], vec_in: [u32; 4], bignum: bool) -> MatrixOpResult {
    let mut acc = 0i128;
    for col in 0..4usize {
        let coeff = i128::from(i32_from_bits(stack[col]));
        let comp = i128::from(i32_from_bits(vec_in[col]));
        acc += coeff * comp;
    }
    let (q16, acc_64, overflow) = narrow_acc_to_q32_and_q16(acc, bignum);
    let (hi, lo) = high_low_u32_i64(acc_64);
    MatrixOpResult {
        ccb_in: [0; 3],
        out_mask: 0x01,
        ext_mask: 0x03,
        out: [q16, 0, 0, 0],
        ext: [hi, lo, 0, 0],
        overflow,
        div_zero: false,
    }
}

fn eval_mul_1x1x4(stack: &[u32; 40], vec_in: [u32; 4], bignum: bool) -> MatrixOpResult {
    let mut res = MatrixOpResult {
        ccb_in: [0; 3],
        out_mask: 0x0F,
        ext_mask: 0x0F,
        out: [0; 4],
        ext: [0; 4],
        overflow: false,
        div_zero: false,
    };
    for idx in 0..4usize {
        let prod = i128::from(i32_from_bits(stack[idx])) * i128::from(i32_from_bits(vec_in[idx]));
        let (q16, acc_64, ovf) = narrow_acc_to_q32_and_q16(prod, bignum);
        let (_, lo) = high_low_u32_i64(acc_64);
        res.out[idx] = q16;
        res.ext[idx] = lo;
        res.overflow |= ovf;
    }
    res
}

fn eval_ccb_conv(
    op: u32,
    [width, height, x01, y01]: [u32; 4],
    [x03, y03, x0123, y0123]: [u32; 4],
    reciprocals: [u32; 2],
    divider: &Divider,
) -> MatrixOpResult {
    let mut result = MatrixOpResult::empty();
    let [inv_w, inv_h] = if op == matrix_op::CCB_CONV {
        let inv_w = divider.divide(width, &mut result);
        let inv_h = divider.divide(height, &mut result);
        result.ext_mask = 0x0C;
        result.ext = [0, 0, inv_w, inv_h];
        [inv_w, inv_h]
    } else {
        reciprocals
    };
    let mut multiply = |a, b| multiply_q16(a, b, divider.bignum, &mut result.overflow);
    let inverse_area = multiply(inv_w, inv_h);
    result.ccb_in = [inverse_area, multiply(inv_w, x01), multiply(inv_w, y01)];
    result.out = [
        multiply(inv_h, x03),
        multiply(inv_h, y03),
        multiply(inverse_area, x0123),
        multiply(inverse_area, y0123),
    ];
    result.out_mask = 0x0F;
    result
}

fn multiply_q16(a: u32, b: u32, bignum: bool, overflow: &mut bool) -> u32 {
    let product = i64::from(i32_from_bits(a)) * i64::from(i32_from_bits(b));
    let (value, product_overflow) = narrow_signed_q16(i128::from(product >> 16), bignum);
    *overflow |= product_overflow;
    value
}

struct Divider {
    numerator: u64,
    signed: bool,
    bignum: bool,
}

impl Divider {
    fn divide(&self, divisor: u32, result: &mut MatrixOpResult) -> u32 {
        let signed_num = i64::from_ne_bytes(self.numerator.to_ne_bytes());
        if divisor == 0 {
            result.div_zero = true;
            return match (self.bignum, self.signed, signed_num < 0) {
                (false, _, _) => 0,
                (true, false, _) => u32::MAX,
                (true, true, true) => MATRIX_BIGNUM_NEG,
                (true, true, false) => MATRIX_BIGNUM_POS,
            };
        }

        // The numerator has 64 bits. The divisor has 32 and is shifted left by
        // 16, so it fits 48 bits and its magnitude is at least 2^16. Division
        // in 64 bits therefore cannot overflow (`i64::MIN / -1` cannot occur),
        // and the quotient's magnitude is at most 2^48, which fits `i64`.
        let (q, min, max) = if self.signed {
            let denom = i64::from(i32_from_bits(divisor)) << 16;
            let q = signed_num / denom;
            debug_assert_eq!(i128::from(signed_num) / i128::from(denom), i128::from(q));
            (q, -0x7FFF_FFFF, 0x7FFF_FFFF)
        } else {
            let q = self.numerator / (u64::from(divisor) << 16);
            debug_assert!(q <= 1 << 48);
            (i64::from_ne_bytes(q.to_ne_bytes()), 0, i64::from(u32::MAX))
        };
        result.overflow |= !(min..=max).contains(&q);
        let q = if self.bignum { q.clamp(min, max) } else { q };
        high_low_u32_i64(q).1
    }
}

const fn is_ccb_conversion(op: u32) -> bool {
    matches!(op, matrix_op::CCB_CONV | matrix_op::CCB_CONV_PREDIV)
}

fn cpu_bank(ctrl: u32) -> u8 {
    u8::from((ctrl & matrix_ctrl::BANK) != 0)
}

/// Decode a CPU stack address. Coefficients are shared and bit 4 selects
/// the logical bank in each of the three vector register groups.
pub(crate) fn matrix_stack_index(offset: u32, ctrl: u32) -> usize {
    let physical_offset = if offset >= 0x0640 {
        offset ^ (u32::from(cpu_bank(ctrl)) << 4)
    } else {
        offset
    };
    ((physical_offset - 0x0600) / 4) as usize
}

const fn bank_in_base(bank: u8) -> usize {
    if bank == 0 { 16 } else { 20 }
}

const fn bank_out_base(bank: u8) -> usize {
    if bank == 0 { 24 } else { 28 }
}

const fn bank_ext_base(bank: u8) -> usize {
    if bank == 0 { 32 } else { 36 }
}

const fn op_latency_b_ticks(op: u32, ctrl: u32) -> (u64, u64) {
    #[allow(
        clippy::cast_lossless,
        reason = "const fn widening of 2-bit delay field"
    )]
    let delay = (ctrl & matrix_ctrl::DELAY_MASK) as u64;
    let base = match op {
        matrix_op::MAC_4X4 | matrix_op::SHORT_DIV => 16,
        matrix_op::MAC_3X3 => 9,
        matrix_op::MAC_3X3_NZ => 24,
        matrix_op::MAC_4X1 | matrix_op::MUL_1X1X4 => 4,
        matrix_op::CCB_CONV => 20,
        matrix_op::CCB_CONV_PREDIV => 8,
        _ => return (1, 1),
    };
    let total = base + delay;
    let early = total.saturating_sub(2);
    (early, total)
}

const fn settled_status(op: u32, overflow: bool, div_zero: bool) -> u32 {
    let mut status = (op & 0x0F) << matrix_status::OP_SHIFT;
    if overflow {
        status |= matrix_status::OVERFLOW;
    }
    if div_zero {
        status |= matrix_status::DIV_ZERO;
    }
    status & MATRIX_STATUS_MASK
}

fn narrow_signed_q16(q16: i128, bignum: bool) -> (u32, bool) {
    if bignum {
        if q16 > BIGNUM_POS_I128 {
            (MATRIX_BIGNUM_POS, true)
        } else if q16 < BIGNUM_NEG_I128 {
            (MATRIX_BIGNUM_NEG, true)
        } else {
            (low_u32_i128(q16), false)
        }
    } else {
        let overflow = !(I32_MIN_I128..=I32_MAX_I128).contains(&q16);
        (low_u32_i128(q16), overflow)
    }
}

fn narrow_acc_to_q32_and_q16(acc: i128, bignum: bool) -> (u32, i64, bool) {
    let (q16, q16_ovf) = narrow_signed_q16(acc >> 16, bignum);
    let acc_ovf = acc > i128::from(i64::MAX) || acc < i128::from(i64::MIN);
    let acc_64 = if bignum && acc > i128::from(i64::MAX) {
        i64::MAX
    } else if bignum && acc < i128::from(i64::MIN) {
        i64::MIN + 1
    } else {
        low_i64_i128(acc)
    };
    (q16, acc_64, q16_ovf || acc_ovf)
}

fn i32_from_bits(bits: u32) -> i32 {
    i32::from_be_bytes(bits.to_be_bytes())
}

fn high_low_u32_i64(val: i64) -> (u32, u32) {
    let b = val.to_be_bytes();
    (
        u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
        u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
    )
}

fn low_i64_i128(val: i128) -> i64 {
    let b = val.to_be_bytes();
    i64::from_be_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]])
}

fn low_u32_i128(val: i128) -> u32 {
    let b = val.to_be_bytes();
    u32::from_be_bytes([b[12], b[13], b[14], b[15]])
}
