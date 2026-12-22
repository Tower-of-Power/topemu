---
system: tdo
component: "DSPP ISA edge cases"
question: "What is `OP_MASK` bit ordering, how does `BSEL=1000` rotate-left-1 handle Carry, what does `0x8000*0x8000` return, and what `C`/`V` flags do `NEG`/`ADDC`/`SUBB`/`A±1` set?"
impact: medium
impact_note: "DSPP fixtures and multi-precision filter math"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1053 — DSPP OP_MASK bit order, BSEL=1000 rotate carry, 0x8000*0x8000 multiply, and ALU C/V flags

- System — `tdo`
- Impact — medium
- Source keys and contract — DSPP specification (`crates/top-dspp/src/lib.rs` §1), S-CLIO-DSPP #442, M-3DO epic #422

## Question

What is the exact bit-to-operand mapping of `OP_MASK` (`NRC[4:0]`), does `BSEL = 1000` with loaded operand `1000` rotate the old Carry or bit 19 into bit 4, what 20-bit result does signed multiply `-1.0 * -1.0` (`0x8000 * 0x8000`) produce, and what exact `C`/`V` flags do `NEG`, `ADDC`, `SUBB`, `A+1`, and `A-1` set?

## Why it matters

DSP fixture tests, multi-precision filter math, and custom DSPP instruments depend on exact flag and rounding semantics on corner inputs.

## What the references say

Patent `WO 94/16383` (pp. 11–14, 26, 28, `official`) lists the five `OP_MASK` fields (`MULT1`, `MULT2`, `ALU1`, `ALU2`, `BS`) without explicitly numbering bits 4..0, states multiplier output is bits `30:11` of the 32-bit signed product (`0x8000 * 0x8000 = +0x4000_0000`, whose bit 30 is `1` unless saturated), and describes `BSEL=1000` + operand `1000` as a "1-bit left rotate of bits 19:4 with bit 19 being rotated into the carry bit." Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_dsp.c:139-145,1145-1285,1340-1350`, `single-source (Opera)`) maps `OP_MASK` bit 4=`MULT1`, 3=`MULT2`, 2=`ALU1`, 1=`ALU2`, 0=`BS`, sets `C`/`V` on `NEG`, `ADDC`, `SUBB`, `A+1`, `A-1` (using 32-bit ALU arithmetic), and rotates bit 19 into both Carry and bit 4 (`Y[19:4]`, ignoring prior Carry). MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/devices/cpu/dspp/dspp.cpp:1040,1275-1435`, `single-source (MAME)`) leaves `OP_MASK` and `BSEL=1000` rotate unimplemented, clears `C` and `V` on `NEG`, clears `V` on `ADDC`/`SUBB`, and clears `C` on `A+1`/`A-1`.

## How it could be settled

Run a small DSPP probe program on real hardware that tests: (1) each single-bit `OP_MASK` (`0x01..0x10`) and observes which operand latch reuses its prior value; (2) `BSEL=1000` with dynamic shift `1000` under `C=0` and `C=1`, logging `ACC` and Carry; (3) `0x8000 * 0x8000`; (4) `NEG`, `ADDC`, `SUBB`, `A+1`, and `A-1` at `0x00000`, `0x7FFFF`, `0x80000`, and `0xFFFFF`, branching on `C` and `V` to record exact flags in EO quick-out latches.

## Current implementation choice

Use 20-bit signed arithmetic for `NEG`/`A+B`/`ADDC`/`A-B`/`SUBB`/`A+1`/`A-1` with full 20-bit `C` and `V` computation, Opera's `OP_MASK` bit order (`b4=MULT1..b0=BS`), Opera's `BSEL=1000` rotate-left-1 (`bit 19 -> bit 4` and `C`), and `(i32(m1) * i32(m2)) >> 11` masked to 20 bits.
