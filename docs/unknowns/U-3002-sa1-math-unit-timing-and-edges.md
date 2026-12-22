---
system: snes
component: "SA-1 arithmetic unit"
question: "What intermediate `MR`/`OF` states appear before 5/6 cycles, what do divide-by-zero and negative exact-multiple division return, and does `$2250` bit 1 clear `OF`?"
impact: medium
impact_note: math routines without wait padding, negative/zero division, and overflow checks
filed_from: "[SA-1 coprocessor specification](../../crates/top-core/src/snes/chips/sa1.rs) (issue #904) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3002 — SA-1 arithmetic unit intermediate states, negative division, divide-by-zero, and overflow edge cases

- System — `snes`
- Impact — medium
- Source keys and contract — SA-1 coprocessor specification (`crates/top-core/src/snes/chips/sa1.rs`), S-SNES-SA1 #904, M-SNES epic #651

## Question

What intermediate values appear in `MR` (`$2306–$230A`) and `OF` (`$230B`) when read fewer than 5 cycles (mul/div) or 6 cycles (cumulative sum) after writing `$2254` (`MBH`), or when `$2250–$2254` is overwritten mid-operation? On real silicon, what quotient and remainder result from (a) division by zero and (b) negative exact-multiple dividends (such as `-6 / 3`), and does writing `$2250` with bit 1 = 1 clear `OF`?

## Why it matters

SA-1 math routines that omit wait cycles, divide negative values, encounter a zero divisor, or inspect `OF` across cumulative-sum chains observe these exact outcomes.

## What the references say

Mesen2 (`20ba206cef`: `Sa1.cpp:245–277,725–774`) models the 5-cycle (mul/div) and 6-cycle (MAC) deadlines by holding the previous `MR` until elapsed cycles reach the threshold (with a `TODO` for clock-by-clock updates), returns `MR = 0` on divide-by-zero, clears `MB` (and `MA` on div), and uses floored negative division but omits `% divisor` so negative exact multiples yield `remainder = divisor` and `quotient = q - 1`. ares (`f14ca4059b`: `io.cpp:355–406`) and bsnes v115 (`8e80d2f8a4`: `io.cpp:395–455`) compute instantaneously with zero latency, return `MR = 0` on divide-by-zero, and compute Euclidean floored division (`0 <= remainder < divisor`, including `remainder = 0` for exact multiples). MAME 0.289 (`sa1.cpp:839–878`) computes instantaneously, returns `MR = 0` on divide-by-zero, uses C++ truncating division toward 0, and preserves `MA`/`MB` after division. Hardware notes (SNESlab / Fullsnes) report that real silicon division by zero yields quotient `$FFFF` (positive dividend) or `$0001` (negative dividend) and remainder `|dividend|` (`single-source`). Neither Mesen2, ares, bsnes, nor MAME clears `OF` on `$2250` bit 1 write, and all four set `OF = $80` on unsigned bit-40 carry-out.

## How it could be settled

Execute a hardware math test ROM on a real SA-1 cartridge sweeping `MA`/`MB` across positive, negative exact-multiple, negative non-multiple, and zero-divisor inputs, reading `$2306–$230B` at 1..7 SA-1 cycles after `$2254` writes, and testing `OF` after `$2250` writes and signed vs unsigned 40-bit wraps.

## Current implementation choice

Follow Mesen2's 5/6-cycle latency gate, `MR = 0` divide-by-zero, `MA`/`MB` clearing rules, and bit-40 `OF` flag (`crates/top-core/src/snes/chips/sa1.rs`, note 7), while flagging Mesen2's exact-multiple negative-dividend bug against ares/bsnes for hardware verification.
