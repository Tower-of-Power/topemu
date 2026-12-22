---
system: snes
component: "65C816 wrapping"
question: "What are the exact bank/page wrapping rules for 16-bit d,S at $00:FFFF, Emulation-mode PEI ($FF), PHB/PHK/COP stack wrap, and (d,X) with DL != 0?"
impact: medium
impact_note: "randomized boundary vectors in SingleStepTests/65816."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1502 — 65C816 emulation-mode wrapping edge cases (`PEI`, `PHB`/`PHK`/`COP`, `d,S`, `(d,X)`)

- System — `snes`
- Impact — medium
- Source keys and contract — 65C816 CPU specification (`crates/top-w65c816/src/lib.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

What are the exact bank- and page-wrapping rules on real W65C816S / 5A22 silicon for four subtle corner cases: (a) 16-bit stack-relative `d,S` crossing `$00:FFFF`, (b) `PEI ($FF)` in Emulation mode with `DL = 0`, (c) Emulation-mode stack pointer wrapping on `PHB`, `PHK`, and `COP` when `S = $0100`, and (d) `(d,X)` indirect pointer high-byte page wrapping when `E = 1` and `DL != 0`?

## Why it matters

`SingleStepTests/65816` exercises randomized boundary addresses (`S = $0100`, `S = $FFFF`, `D = $xx00`, `D = $xx01`, `offset = $FF`), so any off-by-one wrapping mismatch fails vector verification.

## What the references say

- **16-bit `d,S` at `$00:FFFF`:** WDC datasheet and `ares` (`f14ca4059b78`: `wdc65816/memory.cpp:82–87`) wrap both bytes in bank `$00` (`$00:FFFF` -> `$00:0000`). Mesen2 (`20ba206cef5b`: `SnesCpu.Instructions.h:1363–1367`) omits `_readWriteMask = 0xFFFF` on `AddrMode_StkRel()`, allowing the high byte to access `$01:0000`.
- **`PEI ($FF)` with `E = 1, DL = 0`:** `ares` (`instructions-other.cpp:225–226`) uses `readDirectN` (no page wrap, reading `$xxFF` and `$(xx+1)00`), whereas Mesen2 (`SnesCpu.Shared.h:221`, `SnesCpu.Instructions.h:799`) computes the low address via `GetDirectAddress` and the high byte via `(_operand + 1) & 0xFFFF` (giving the same result for `DL = 0, offset = $FF` unless `offset` wrapped).
- **`PHB`, `PHK`, `COP` at `S = $0100`, `E = 1`:** Both Mesen2 (`SnesCpu.Instructions.h:471,813,825`) and `ares` (`instructions-other.cpp:58–62,171–174`, `instruction.hpp:79,143`) wrap `S` within `$0100–$01FF` on `PHB`, `PHK`, and `COP`, while allowing `PLB` (`PopByte(false)` / `pullN()`) to cross `$01FF -> $0200` before clamping `SH = $01`.
- **`(d,X)` with `E = 1, DL != 0`:** Both Mesen2 (`SnesCpu.Shared.h:490–503`) and `ares` (`wdc65816/memory.cpp:62–67`) implement the WDC silicon quirk where the high pointer byte wraps within the page of `(D + d + X)`.

## How it could be settled

Verify every one of the four cases directly against the real-silicon `SingleStepTests/65816` `v1` corpus (`02.e.json`, `4b.e.json`, `8b.e.json`, `ab.e.json`, `d4.e.json`, `a3.n.json`, `a1.e.json`) during `#871`, and cross-check on a real SNES 5A22 if any W65C816S vs 5A22 discrepancy appears.

## Current implementation choice

Adopt WDC / `ares` bank-$00 16-bit wrapping for `d,S` and `PEI`, and consensus `PHB`/`PHK`/`COP` page-1 wrap (`PLB` crossing before clamping `SH = $01`). Real-silicon `SingleStepTests/65816` `v1/01.e.json` (`01 e 328`, `01 e 366`) confirms that `(d,X)` with `E=1, DL!=0` does **not** page-wrap the high pointer byte; only `E=1, DL==0` wraps within the direct page.
