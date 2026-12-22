---
system: tdo
component: "DSPP DAC buffer / overrun"
question: "What are the exact bit positions of `LFTFULL`/`RGTFULL` in `0x0EB`, how does the 64-bit DAC output stack handle over/underflow, and what latches `DSPPError`?"
impact: medium
impact_note: "free-running audio output and overrun recovery"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1054 — DSPP AudioOutStatus (0x0EB) bit layout, 64-bit DAC buffer, and overrun DSPPError

- System — `tdo`
- Impact — medium
- Source keys and contract — DSPP specification (`crates/top-dspp/src/lib.rs` §2, §4), S-CLIO-DSPP #442, M-3DO epic #422

## Question

What are the exact bit positions of `AUDLOCK`, `LFTFULL`, and `RGTFULL` in `AudioOutStatus` (`0x0EB`), what happens when DSPP writes `0x3FE`/`0x3FF` while the 64-bit (2 stereo pair) DAC output stack is full (or fails to write before the next `AUDWS` pop), and which conditions set `DSPPGW` (`0x17FC`) `DSPPError` (bit 4 on Red/Green) and `DSPPReset` (bit 3)?

## Why it matters

Free-running (`AUDLOCK = 0`) audio programs poll `0x0EB` before writing stereo outputs, and diagnostic/recovery code inspects `0x17FC` to detect DSPP overruns or illegal operand decoding.

## What the references say

Patent `WO 94/16383` (pp. 15, 20–21, `official`) and `Opera Hardware Specification` (§3.13.5 p. 76, `official`) confirm that `0x0EB` exposes `AUDLOCK`, `LFTFULL`, and `RGTFULL` for a 64-bit (2 stereo pair) double-buffered DAC output stack and that cyclic reset restarts `PC = 0` on overrun, but do not print the exact bit numbers of `LFTFULL`/`RGTFULL` inside `0x0EB`. `Opera Hardware Addresses` (p. 33, `official`) documents `DSPPGW` bit 4 `DSPPError` ("set if DSPP has erred; hw sets, sw clrs") and bit 3 `DSPPReset` ("set when DSPP resets; hw sets, sw clrs") without enumerating all error triggers beyond `ERROR_O` in Appendix II (calling `HIGH_PRIORITY` with no active request). Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_dsp.c:294,358`) returns the raw value last written to `0x3EB` and does not model the 2-pair DAC buffer or `DSPPError`. MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/devices/cpu/dspp/dspp.cpp:74,2095-2104`) leaves `0x0EB` unmapped and uses an 8-word Bulldog output FIFO.

## How it could be settled

Run a DSPP probe on real hardware with `AUDLOCK = 0` that writes `0x3FE` once, twice, and three times (and likewise `0x3FF`) while sampling `0x0EB` into EO quick-out latches, then triggers an intentional cyclic overrun and an unmatched operand-count instruction while reading `0x0340_17FC` from ARM60.

## Current implementation choice

Model a 2-stereo-pair DAC output FIFO (overwriting the newest slot on overflow, repeating last sample on underflow), expose `AUDLOCK` at bit 15 of `0x0EB` with `LFTFULL`/`RGTFULL` status bits, hard-restart `PC = 0` on cyclic overrun, and latch `DSPPError` on `OPERAND_LOADER` unmatched-request fault.
