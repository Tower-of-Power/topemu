// SPDX-License-Identifier: MPL-2.0
//! # MC68000 integer and CCR equations: flags, divide, multiply and BCD
//!
//! Spec sections 5.2.1 and 5.3.1-5.3.3 (see the crate header). The
//! `Op` dispatch in this module implements these equations.
//! #### 5.2.1 Shared flag equations
//!
//! For an operation of width `N` bits (`N` is 8, 16, or 32), write `sm`, `dm`, and `rm` for bit `N-1` of the source, the destination, and the `N`-bit result. `X` is the extend bit **before** the operation unless a line below assigns it. These are the ordinary two's-complement rules (`official`, `MC68000UM` programmer's model). Section 5.3 overrides them where silicon does not follow the manual's "undefined".
//!
//! - **ADD** (`ADD`, `ADDI`, `ADDQ` to a destination other than `An`): `C = X` = carry out of bit `N-1`. `V = (sm == dm) && (rm != dm)`. `N = rm`. `Z = (result == 0)`.
//! - **ADDX**: same carry, overflow, and `N` as ADD, with `X` included in the sum. `Z` is cleared when the result is nonzero and is otherwise left as it was.
//! - **SUB** (`SUB`, `SUBI`, `SUBQ` to a destination other than `An`): destination minus source. `C = X` = borrow out of bit `N-1`. `V = (sm != dm) && (rm != dm)`. `N = rm`. `Z = (result == 0)`.
//! - **SUBX**: same as SUB with `X` included in the subtraction, and the same sticky `Z` as ADDX.
//! - **CMP** (`CMP`, `CMPI`, `CMPA`, `CMPM`): same `N`, `Z`, `V`, and `C` as SUB. **`X` is not written.** `CMPA.W` sign-extends the source and compares it with the full 32-bit `An`.
//! - **NEG**: `0 - destination`. `V = 1` exactly when the operand is the most negative `N`-bit value. `C = 1` exactly when the operand is not zero. `X = C`. `N` and `Z` come from the result.
//! - **NEGX**: `0 - destination - X`, with sticky `Z`.
//! - **MOVE** to `Dn` or memory: `N` and `Z` from the sized result, `V = 0`, `C = 0`, `X` unchanged. **MOVEA, ADDA, SUBA, and ADDQ/SUBQ to `An` change no CCR bit.**
//! - **AND, OR, EOR, NOT**, and the immediate forms that are not writes to `CCR` or `SR`: `N` and `Z` from the sized result, `V = 0`, `C = 0`, `X` unchanged.
//! - **ADDQ / SUBQ to `An`**: the immediate is `1..8` (encoding `0` means `8`). It is added to or subtracted from the full 32-bit `An`. `.W` and `.L` are that same 32-bit operation. CCR unchanged. This sentence overrides the stars in §5.2.
//!
//! ---
//!
//! ### 5.3 Undocumented & Edge-Case Instruction Behaviour
//!
//! #### 5.3.1 `DIVU.W` and `DIVS.W` — Semantics, Undocumented Flags & Data-Dependent Timing
//!
//! **Operands**: 32-bit dividend in `Dn`, 16-bit divisor from `<ea>`. Result stored in `Dn` as `(remainder << 16) | (quotient & 0xFFFF)`. On overflow or divide-by-zero, `Dn` is **unchanged**.
//!
//! 1. **Divide by Zero (`divisor == 0`)** (`hw-measured` / `consensus`: `ref: mame@460cd42:src/devices/cpu/m68000/m68000-sip.cpp` `divu_w_ds_dd_ip`, `divs_w_ds_dd_ip`; `ref: Moira@67e7a46:Moira/MoiraALU_cpp.h:1282-1330`, `MoiraExec_cpp.h:4451-4475`):
//!    - **Flags are modified BEFORE stacking `SR` for the Divide-by-Zero exception (vector 5)!**
//!    - `DIVU` by zero: `N = bit31(dividend)`, `Z = (dividend[31:16] == 0)`, `V = 0`, `C = 0`, `X` unchanged. (Microcode `dvum2` executes `high16(dividend) - 0` in the same cycle it branches on `divisor == 0`.)
//!    - `DIVS` by zero: `N = 0`, `Z = 1`, `V = 0`, `C = 0`, `X` unchanged. (Microcode `dvs03` executes `0 - 0` in the same cycle it branches on `divisor == 0`.)
//!    - Total clocks (including vector 5 exception): `38(4/3) + EA_read` (microcode: `EA_read` + `4` internal + `34` trap = `38 + EA_read`, with stacked `PC` = address of next instruction).
//!
//! 2. **Overflow** (`consensus` / silicon microcode: `ref: fx68k@0602ee4:fx68kAlu.sv:315-320`; `ref: mame@460cd42:m68000-sip.cpp`; `ref: Moira@67e7a46:MoiraALU_cpp.h:1161-1226`; `ref: ares@f14ca4059:ares/component/processor/m68000/instructions.cpp:457-460,526-529`):
//!    - `DIVU` overflows when `quotient > 0xFFFF`, equivalently `(dividend >> 16) >= divisor` (early overflow, detected before the 15 iterations).
//!    - `DIVS` overflows when:
//!      - **Early overflow**: `(|dividend| >> 16) >= |divisor|` (using unsigned 32-bit `|dividend| = dividend < 0 ? 0u - dividend : dividend`, so `-2^31` has `|dividend| = 0x80000000`, which overflows for `divisor == -1` as `0x8000 >= 1` and for `divisor == -32768` (`0x8000`) as `0x8000 >= 0x8000` — wait: `-2^31 / -32768 = +65536`, which overflows signed 16-bit!).
//!      - **Late overflow** (detected after the 15-iteration magnitude loop, during quotient sign correction): the unsigned magnitude fits in 16 bits but the signed quotient is outside `[-32768, +32767]`. `dividend = 0xFFFF8000`, `divisor = 1` → quotient `-32768` is **valid**. `dividend = 0x00008000`, `divisor = 1` → quotient `+32768` overflows. A late overflow, positive or negative, still spends the full loop and then discards the quotient.
//!    - **Undocumented overflow flags on MC68000**: For BOTH `DIVU` and `DIVS` (both early and late overflow), the MC68000 ALU (`OP_EXT`, column 5) ALWAYS sets:
//!      **`V = 1, N = 1, Z = 0, C = 0`** (`X` unchanged).
//!      *(Motorola PRM lists `N` and `Z` as "undefined", but real MC68000 silicon deterministically produces `N = 1, Z = 0`.)*
//!
//! 3. **Normal Completion (`!overflow && divisor != 0`)**:
//!    - `DIVS` truncates quotient toward zero; remainder has the **same sign as the dividend** (or zero).
//!    - Flags: `N = bit15(quotient)`, `Z = (quotient == 0)`, `V = 0`, `C = 0`, `X` unchanged.
//!
//! 4. **Clocks, excluding `EA_read`.** The totals below include the final 4-clock program prefetch. Shifts of the partial remainder are 32-bit and wrap. Comparisons with `divisor << 16` are unsigned. The loop runs **15 times**, not 16 (`consensus`: precise `ref: Moira@67e7a46` built with `MOIRA_PRECISE_TIMING`; `ref: ares@f14ca4059:ares/component/processor/m68000/instructions.cpp:437-555`; `ref: SingleStepTests/m68000@64b2531` register-direct `DIVU` 371/371 and `DIVS` 372/372 matched this rule). UM Table **8-4** (not 8-5) prints the maxima as `140` and `158`. Those printed maxima are not the endpoints below.
//!
//!    **`DIVU`**:
//!    - If the high 16 bits of the dividend are greater than or equal to the divisor, the divide overflows before the loop: **10 clocks**.
//!    - Otherwise the partial remainder starts as the dividend. Each of the 15 iterations tests bit 31, shifts the partial left by one, and then:
//!      - Bit 31 was set: subtract `(divisor << 16)`. This iteration costs **4 clocks**.
//!      - Bit 31 was clear and the shifted partial is greater than or equal to `(divisor << 16)`: subtract. This iteration costs **6 clocks**.
//!      - Bit 31 was clear and the shifted partial is smaller: do not subtract. This iteration costs **8 clocks**.
//!    - Setup, the 15 iterations, finish, and the prefetch add to **76 clocks** when every iteration is the 4-clock case, and **136 clocks** when every iteration is the 8-clock case. Dividend `0`, divisor `1` is the 136-clock case (precise Moira). The old "38 microcycles = setup 6 + 15×2 + finish 10" sentence is only the 76-clock minimum, mislabeled as a range.
//!
//!    **`DIVS`**:
//!    - Early overflow, `(|dividend| >> 16) >= |divisor|`: **16 clocks** when the dividend is non-negative, **18 clocks** when it is negative.
//!    - Otherwise, including late signed overflow, the magnitude loop runs to completion and the sign correction runs before the result is either written or discarded. Let `Q` be the 16-bit unsigned magnitude of the quotient, and let `z` be the number of `0` bits among `Q` bits `15` through `1` (bit 0 is not counted; `z` is `0..15`). The cost is the base below plus `2 * z` clocks:
//!      - Dividend ≥ 0 and divisor ≥ 0: base **120**.
//!      - Dividend ≥ 0 and divisor < 0: base **122**.
//!      - Dividend < 0 and divisor < 0: base **124**.
//!      - Dividend < 0 and divisor ≥ 0: base **126**.
//!    - Closed range of this path: **120 through 156** inclusive. The minimum 120 is reached by `65534 / +1`, which is a late overflow (full loop, quotient discarded, `V = N = 1`, `Z = C = 0`, `Dn` unchanged). The maximum 156 is `-1 / +2` (precise Moira). Do not use 158.
//!
//! #### 5.3.2 `MULU.W` and `MULS.W` — Data-Dependent Timing Formulas
//!
//! **Flags**: `N = bit31(result)`, `Z = (result == 0)`, `V = 0`, `C = 0`, `X` unaffected.
//!
//! **Exact Clocks** (`official`, `MC68000UM §8.4`; `consensus`: `ref: Moira@67e7a46:MoiraALU_cpp.h:882-899`; `ref: ares@f14ca4059:instructions.cpp:871-901`; YACHT lines 1214–1236):
//! - **`MULU.W <ea>, Dn`**: `EA_read + 38 + 2 * popcount16(src)` clocks. Register form: `38` when `src = $0000`, `70` when `src = $FFFF`.
//! - **`MULS.W <ea>, Dn`**: `EA_read + 38 + 2 * popcount16(((src << 1) ^ src) & 0xFFFF)` clocks. That popcount is the number of `01` or `10` transitions in the 17-bit value `{src[15:0], 0}`. Register-form endpoints, before `EA_read`: `$0000` → **38**, `$FFFF` → **40**, `$5555` → **70**, `$AAAA` → **68**. `$FFFF` and `$AAAA` are not the same costs as `$0000` and `$5555` (`consensus`: precise `ref: Moira@67e7a46`; the formula above).
//! - The final `np` runs **before** the idle run (`[EA_read] np`, then the idles). The Group-1 sample is that prefetch, not the last idle (§6.3). The product is written to `Dn` after the idles.
//!
//! #### 5.3.3 `ABCD`, `SBCD`, `NBCD` — Hardware-Verified Result and Undocumented `N`/`V`/`Z` Flags
//!
//! Motorola's programmer's manual documents `N` and `V` as undefined and warns that `Z` is only cleared when the result is nonzero. The equations below are deterministic for non-BCD nibbles `A–F` as well as for legal BCD. `ABCD` and `SBCD` each have an independent destination and source, so each is `256 × 256 × 2 × 2 = 262,144` tuples of `(dst, src, X, Z)`. **`NBCD` has no independent destination** (`dst` is fixed at 0); its domain is `(operand, X, Z) = 1,024` tuples. Precise Moira matched those three counts (`ref: Moira@67e7a46:MoiraALU_cpp.h:310-393`). The same equations match FX68K (`ref: fx68k@0602ee4:fx68kAlu.sv:298,457-488`) and ares (`ref: ares@f14ca4059:instructions.cpp:903-936,1154-1187`) (`consensus`). `flamewing/68k-bcd-verifier` reports a sweep on a Model 1 and a Genesis 3 VA2; this revision did not re-run that capture and does not identify a board log, so that hardware claim is a citation of the project rather than a measurement made here.
//!
//! **`ABCD` (`dst = dst + src + X`, 8-bit)**:
//! ```text
//! raw    = (u16)(dst & 0xFF) + (u16)(src & 0xFF) + (u16)X
//! bin    = raw & 0xFF
//! hcarry = ((dst ^ src ^ raw) & 0x10) != 0       // binary carry out of bit 3
//! bcarry = (raw & 0x100) != 0                    // binary carry out of bit 7
//!
//! low_c  = hcarry || ((bin & 0x0F) > 9)
//! htemp  = (u16)bin + (low_c ? 0x06 : 0x00)
//! high_c = bcarry || ((htemp & 0xF0) > 0x90) || ((htemp & 0x100) != 0)
//! res16  = htemp + (high_c ? 0x60 : 0x00)
//! result = (u8)(res16 & 0xFF)
//!
//! C = X  = bcarry || ((res16 & 0x100) != 0)      // equivalently: high_c
//! V      = ((~bin) & result & 0x80) != 0         // 0->1 transition of bit 7 during BCD correction
//! N      = (result & 0x80) != 0
//! if result != 0: Z = 0                          // NEVER sets Z!
//! ```
//!
//! **`SBCD` (`dst = dst - src - X`, 8-bit) and `NBCD` (`dst = 0 - src - X`, 8-bit)**:
//! ```text
//! // For NBCD, set dst = 0
//! raw    = (u16)(dst & 0xFF) - (u16)(src & 0xFF) - (u16)X
//! bin    = (u8)(raw & 0xFF)
//! hcarry = ((dst ^ src ^ raw) & 0x10) != 0       // binary borrow out of bit 3
//! bcarry = (raw & 0x100) != 0                    // binary borrow out of bit 7
//!
//! res16  = (u16)bin
//! if hcarry:
//!     res16 = (res16 - 0x06) & 0x1FF
//! if bcarry:
//!     res16 = (res16 - 0x60) & 0x1FF
//! result = (u8)(res16 & 0xFF)
//!
//! C = X  = bcarry || ((res16 & 0x100) != 0)      // borrow from binary sub OR from -0x06 underflow
//! V      = (bin & (~result) & 0x80) != 0         // 1->0 transition of bit 7 during BCD correction
//! N      = (result & 0x80) != 0
//! if result != 0: Z = 0                          // NEVER sets Z!
//! ```
//! *(`ABCD` and `SBCD` use the 262,144-tuple domain. `NBCD` is the same subtraction with `dst = 0`, so it is the 1,024-tuple domain, not a second 262,144.)*
// The MC68000 integer and CCR equations in spec §5.2.1 and §5.3.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use crate::Size;

pub(crate) const X: u16 = 0x10;
pub(crate) const N: u16 = 8;
pub(crate) const Z: u16 = 4;
pub(crate) const V: u16 = 2;
pub(crate) const C: u16 = 1;

impl Size {
    pub(crate) const fn mask(self) -> u32 {
        match self {
            Self::Byte => 0xff,
            Self::Word => 0xffff,
            Self::Long | Self::Unsized => u32::MAX,
        }
    }

    pub(crate) const fn sign(self) -> u32 {
        (self.mask() >> 1) + 1
    }

    pub(crate) const fn bytes(self) -> u32 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Long | Self::Unsized => 4,
        }
    }
}

pub(crate) const fn sign_byte(value: u16) -> u32 {
    value as i8 as i32 as u32
}
pub(crate) const fn sign_word(value: u16) -> u32 {
    value as i16 as i32 as u32
}

fn flag(bit: u16, set: bool) -> u16 {
    if set { bit } else { 0 }
}

pub(crate) fn nz(value: u32, size: Size) -> u16 {
    flag(N, value & size.sign() != 0) | flag(Z, value & size.mask() == 0)
}

pub(crate) fn logic(sr: u16, value: u32, size: Size) -> u16 {
    (sr & !0xf) | nz(value, size)
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum Op {
    Add,
    Sub,
    Compare,
    And,
    Or,
    Xor,
    Neg,
    Negx,
    Not,
    Clr,
    Tst,
    Addx,
    Subx,
    Abcd,
    Sbcd,
}

pub(crate) fn binary(op: Op, size: Size, sr: u16, dst: u32, src: u32) -> (u32, u16) {
    let src = src & size.mask();
    let dst = dst & size.mask();
    let extend = op.is_addx_or_subx_or_negx();
    let carry_in = u32::from(extend && sr & X != 0);
    let (src, dst) = match op {
        Op::Neg | Op::Negx => (dst, 0),
        Op::Add
        | Op::Sub
        | Op::Compare
        | Op::And
        | Op::Or
        | Op::Xor
        | Op::Not
        | Op::Clr
        | Op::Tst
        | Op::Addx
        | Op::Subx
        | Op::Abcd
        | Op::Sbcd => (src, dst),
    };
    let value = match op {
        Op::Add | Op::Addx => dst.wrapping_add(src).wrapping_add(carry_in),
        Op::Sub | Op::Subx | Op::Compare | Op::Neg | Op::Negx => {
            dst.wrapping_sub(src).wrapping_sub(carry_in)
        }
        Op::And => return (dst & src, logic(sr, dst & src, size)),
        Op::Or => return (dst | src, logic(sr, dst | src, size)),
        Op::Xor => return (dst ^ src, logic(sr, dst ^ src, size)),
        Op::Not => return (!dst & size.mask(), logic(sr, !dst, size)),
        Op::Clr => return (0, logic(sr, 0, size)),
        Op::Tst => return (dst, logic(sr, dst, size)),
        Op::Abcd | Op::Sbcd => return bcd(op.is_abcd(), sr, dst, src),
    } & size.mask();
    let subtract = !op.is_add_or_addx();
    let carry = if subtract {
        u64::from(dst) < u64::from(src) + u64::from(carry_in)
    } else {
        u64::from(dst) + u64::from(src) + u64::from(carry_in) > u64::from(size.mask())
    };
    let signs = (dst ^ src) & size.sign() != 0;
    let overflow = signs == subtract && (dst ^ value) & size.sign() != 0;
    let mut flags = logic(sr, value, size) | flag(C, carry) | flag(V, overflow);
    if extend && sr & Z == 0 {
        flags &= !Z;
    }
    if !op.is_compare() {
        flags = (flags & !X) | flag(X, carry);
    }
    (value, flags)
}

fn bcd(add: bool, sr: u16, dst: u32, src: u32) -> (u32, u16) {
    let x = u32::from(sr & X != 0);
    let (result, carry, overflow) = if add {
        let raw = dst + src + x;
        let bin = raw & 0xff;
        let low = (dst ^ src ^ raw) & 0x10 != 0 || bin & 15 > 9;
        let temp = bin + if low { 6 } else { 0 };
        let high = raw & 0x100 != 0 || temp & 0xf0 > 0x90 || temp & 0x100 != 0;
        let result = temp + if high { 0x60 } else { 0 };
        (result, high, !bin & result & 0x80 != 0)
    } else {
        let raw = dst.wrapping_sub(src + x);
        let bin = raw & 0xff;
        let low = (dst ^ src ^ raw) & 0x10 != 0;
        let high = raw & 0x100 != 0;
        let result = bin
            .wrapping_sub(if low { 6 } else { 0 })
            .wrapping_sub(if high { 0x60 } else { 0 });
        (
            result,
            high || result & 0x100 != 0,
            bin & !result & 0x80 != 0,
        )
    };
    let result = result & 0xff;
    (
        result,
        (sr & !0x1f)
            | flag(X | C, carry)
            | flag(V, overflow)
            | flag(N, result & 0x80 != 0)
            | flag(Z, result == 0 && sr & Z != 0),
    )
}

pub(crate) fn condition(sr: u16, cc: u16) -> bool {
    let n = sr & N != 0;
    let z = sr & Z != 0;
    let v = sr & V != 0;
    let c = sr & C != 0;
    let yes = match (cc >> 1) & 7 {
        0 => true,
        1 => !c && !z,
        2 => !c,
        3 => !z,
        4 => !v,
        5 => !n,
        6 => n == v,
        _ => n == v && !z,
    };
    yes ^ (cc & 1 != 0)
}

/// Operation is the encoded AS, LS, ROX or RO group (0 through 3).
pub(crate) fn shift(size: Size, sr: u16, value: u32, count: u8, op: u16, left: bool) -> (u32, u16) {
    let mut value = value & size.mask();
    let mut x = sr & X != 0;
    let mut carry = op == 2 && x;
    let mut overflow = false;
    for _ in 0..count {
        let was_negative = value & size.sign() != 0;
        carry = if left { was_negative } else { value & 1 != 0 };
        let fill = match op {
            0 => !left && was_negative,
            1 => false,
            2 => x,
            _ => carry,
        };
        value = if left {
            ((value << 1) | u32::from(fill)) & size.mask()
        } else {
            (value >> 1) | if fill { size.sign() } else { 0 }
        };
        overflow |= op == 0 && left && was_negative != (value & size.sign() != 0);
        if op != 3 {
            x = carry;
        }
    }
    (
        value,
        (sr & !0x1f) | nz(value, size) | flag(X, x) | flag(C, carry) | flag(V, overflow),
    )
}

pub(crate) fn divide(sr: u16, dividend: u32, divisor: u16, signed: bool) -> (Option<u32>, u16, u8) {
    if divisor == 0 {
        let flag_operand = if signed { 0 } else { dividend >> 16 };
        return (None, logic(sr, flag_operand, Size::Word), 0);
    }
    let dividend_negative = signed && (dividend as i32) < 0;
    let divisor_negative = signed && (divisor as i16) < 0;
    let a = if signed {
        (dividend as i32).unsigned_abs()
    } else {
        dividend
    };
    let b = u32::from(if signed {
        (divisor as i16).unsigned_abs()
    } else {
        divisor
    });
    let overflow_flags = (sr & !0xf) | N | V;
    if a >> 16 >= b {
        let clocks = if signed {
            16 + 2 * u8::from(dividend_negative)
        } else {
            10
        };
        return (None, overflow_flags, (clocks - 4) / 2);
    }

    let magnitude = a / b;
    let clocks = if signed {
        let base = match (dividend_negative, divisor_negative) {
            (false, false) => 120,
            (false, true) => 122,
            (true, true) => 124,
            (true, false) => 126,
        };
        base + 2 * (15 - (magnitude >> 1).count_ones() as u8)
    } else {
        let mut clocks = 76;
        let mut partial = a;
        let threshold = b << 16;
        for _ in 0..15 {
            let top = partial & 0x8000_0000 != 0;
            partial <<= 1;
            if top || partial >= threshold {
                partial = partial.wrapping_sub(threshold);
                clocks += if top { 0 } else { 2 };
            } else {
                clocks += 4;
            }
        }
        clocks
    };
    let idles = (clocks - 4) / 2;
    let negative = dividend_negative ^ divisor_negative;
    if signed && magnitude > 32767 + u32::from(negative) {
        return (None, overflow_flags, idles);
    }
    let q = if negative {
        magnitude.wrapping_neg()
    } else {
        magnitude
    } & 0xffff;
    let r = a % b;
    let r = if dividend_negative {
        r.wrapping_neg()
    } else {
        r
    };
    (Some(r << 16 | q), logic(sr, q, Size::Word), idles)
}

impl Op {
    pub(crate) const fn is_abcd(self) -> bool {
        match self {
            Op::Abcd => true,
            Op::Add
            | Op::Sub
            | Op::Compare
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Negx
            | Op::Not
            | Op::Clr
            | Op::Tst
            | Op::Addx
            | Op::Subx
            | Op::Sbcd => false,
        }
    }

    pub(crate) const fn is_compare(self) -> bool {
        match self {
            Op::Compare => true,
            Op::Add
            | Op::Sub
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Negx
            | Op::Not
            | Op::Clr
            | Op::Tst
            | Op::Addx
            | Op::Subx
            | Op::Abcd
            | Op::Sbcd => false,
        }
    }

    pub(crate) const fn is_addx_or_subx_or_negx(self) -> bool {
        match self {
            Op::Addx | Op::Subx | Op::Negx => true,
            Op::Add
            | Op::Sub
            | Op::Compare
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Not
            | Op::Clr
            | Op::Tst
            | Op::Abcd
            | Op::Sbcd => false,
        }
    }

    pub(crate) const fn is_add_or_addx(self) -> bool {
        match self {
            Op::Add | Op::Addx => true,
            Op::Sub
            | Op::Compare
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Negx
            | Op::Not
            | Op::Clr
            | Op::Tst
            | Op::Subx
            | Op::Abcd
            | Op::Sbcd => false,
        }
    }

    pub(crate) const fn is_compare_or_tst(self) -> bool {
        match self {
            Op::Compare | Op::Tst => true,
            Op::Add
            | Op::Sub
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Negx
            | Op::Not
            | Op::Clr
            | Op::Addx
            | Op::Subx
            | Op::Abcd
            | Op::Sbcd => false,
        }
    }
}
