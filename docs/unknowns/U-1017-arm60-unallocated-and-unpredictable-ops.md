---
system: 3do
component: "ARM60 ISA corners"
question: "How does ARM60 silicon execute unallocated `000`/ARMv4 encodings, empty `LDM`/`STM`, `MLA Rd==Rm`, User `SPSR`/`TEQP`/`MOVS PC`, and `MSR` `s`/`x` bits?"
impact: low
impact_note: separates real silicon traps from emulator divergences
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1017 — ARM60 silicon behaviour on unallocated encodings and unpredictable corners

- System — `3do`
- Impact — low
- Source keys and contract — ARM60 specification (`crates/top-arm/src/armv3.rs` notes 1, 4, 6, 7), M-3DO epic #422, issue #436

## Question

How does real ARM60 silicon (`DA86C06020XV` / `P60ARM`) execute each encoding that the ARM60 datasheet leaves unallocated or unpredictable:
1. `000`-space multiply holes (bits 7:4 = `1011`/`1101`/`1111`, bit 23 = `1` long-multiply space, and `BX` `cond 00010010 11111111 11110001 Rm`);
2. Writing invalid `M[4:0]` patterns (including ARMv4 `System` `11111`) or `MSR` `s`/`x` mask bits (`18:17 != 00`) into `CPSR`/`SPSR`;
3. `MRS`/`MSR` targeting `SPSR` in User mode;
4. `TEQP`/`TSTP`/`CMPP`/`CMNP` (`Rd = 15, S = 1`) in User32 mode (no-op vs updating `N,Z,C,V`), and the
   other data-processing opcodes with `Rd = 15, S = 1` in User mode (`MOVS PC`, `SUBS PC`, ...), which
   also write `R15`: `CPSR` unchanged vs updated `N,Z,C,V`;
5. `MLA` with `Rd == Rm`;
6. Empty-list `LDM`/`STM` (`rlist == 0`) and `LDM`/`STM` with `S = 1, W = 1` and `R15` absent (user-bank vs current-bank writeback).

## Why it matters

Different emulators disagree on every one of these corners: MAME erroneously executes ARMv4 halfword and long-multiply encodings on `ARM60`, Opera treats `TEQP` in privileged 32-bit modes as a plain flag test without restoring `SPSR`, and `SingleStepTests/ARM7TDMI` encodes `NanoBoyAdvance` ARM7TDMI rules rather than ARM60 silicon. Knowing real ARM60 behaviour separates silicon bugs from emulator quirks.

## What the references say

- Zarlink ARM60 Data Sheet (`DS3553` Issue 4.2): §4.1 p.19 states some undefined encodings (such as a multiply with bit 6 = 1) do **not** trap as Undefined; §4.4.4 p.28 says the form that writes `R15` and restores `CPSR` "shall not be used in User mode" and gives no result; §4.4.6 p.28 states `TEQP` in User32 "does nothing"; §4.5.1 p.30 forbids `SPSR` in User mode; §4.6.1 p.34 states `MLA` with `Rd == Rm` is meaningless; §4.8.1/4.8.4 forbid empty lists and `S=1, W=1`. Confidence: `official`.
- Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_arm.c:695-715, 927, 998, 1278-1344, 1679-1715`): forces `M[4] = 1`, ignores `TEQP` `SPSR -> CPSR`, returns `Rn` for `MLA` with `Rd == Rm`, and writes back `LDM/STM S+W` to the User bank. Confidence: `single-source (Opera)`.
- MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/devices/cpu/arm7/arm7ops.cpp:976-1046, 1254-1286, 1455-1525, 2175-2250`): executes halfword/long-multiply opcodes on `m_archRev == 3`, traps `cond 00010 xx0` with bits 7:4 != 0, returns `CPSR` for User `MRS SPSR`, updates flags on User `TEQP`, and transfers `R15` + `+/-0x40` on empty `LDM`/`STM`. Confidence: `single-source (MAME)`.
- `SingleStepTests/ARM7TDMI` vectors: in User mode, the failing cases with `Rd = 15, S = 1` (#1959) expect `N,Z,C,V` from the ALU. The vectors describe an ARM7TDMI. Confidence for ARM60: `none`.

## How it could be settled

Run a single-instruction probe CD-R on real FZ-1 and GoldStar hardware (installing an Undefined Instruction handler) to record traps, register outputs, and `CPSR` mutations for each corner above.

## Current implementation choice

The core (`crates/top-arm/src/armv3/`) follows official ARM60 datasheet semantics where stated (`TEQP` privileged `SPSR -> CPSR`, `MUL` with `Rd == Rm` yields `0`, no ARMv4 halfword/long-multiply/`BX`/`System` instructions). The vector test excludes these unpredictable cases (`ARMv3` note 14).

For `Rd = 15, S = 1` in User mode, the core writes `R15` when the opcode has a result and leaves `CPSR` unchanged. The datasheet defines `S` with `Rd = 15` as a move from `SPSR` to `CPSR`, not as a flag update, and User mode has no `SPSR` to move. §4.4.6 agrees on the `CPSR` half: it says that `TEQP` does nothing in User mode.
