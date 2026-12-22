---
system: snes
component: "5A22 math ALU"
question: "Does the multiply/divide ALU pause during DMA/HDMA/refresh, and what happens when $4203/$4206 is written on the exact final cycle of an active op?"
impact: medium
impact_note: "early ALU reads and tight back-to-back math loops."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1508 — 5A22 multiply/divide ALU clocking during DMA/refresh and write-on-last-cycle behaviour

- System — `snes`
- Impact — medium
- Source keys and contract — 5A22 board specification (`crates/top-core/src/snes/board.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

(1) Does the 5A22 hardware multiply/divide ALU advance during GPDMA, HDMA, and WRAM DRAM refresh stalls, or strictly on 65C816 CPU machine cycles? (2) When software writes `WRMPYB` (`$4203`) or `WRDIVB` (`$4206`) on the exact final cycle of an in-progress multiply or divide, what are the resulting values of `RDDIV`, `RDMPY`, and whether a new operation starts?

## Why it matters

Software overlapping hardware math (`$4203`/`$4206`) with short DMAs, HDMA, or mid-line WRAM refresh — or issuing back-to-back math operations at tight cycle margins — can read corrupted or unexpected values from `$4214–$4217` if ALU stepping or busy-blocking differs by even one cycle.

## What the references say

Mesen2 (`20ba206cef5b`: `Core/SNES/AluMulDiv.cpp:15–116`) drives the ALU purely from `_cpu->GetCycleCount()` (so DMA, HDMA, and WRAM refresh never tick the ALU), runs `Run(true)` (`cpuCycle - 1`) before checking `blockWrite = _divCounter > 0 || _multCounter > 0`, then runs `Run(false)` (`cpuCycle`): if a write to `$4203` lands on the exact final cycle (`blockWrite == true` yet counters just hit `0`), it overwrites `RDDIV = (value << 8) | MultOperand1` without starting a new multiply. `ares` (`f14ca4059b78`: `ares/sfc/cpu/memory.cpp:5,15,22`, `timing.cpp:23–28,74–90`, `io.cpp:150–179`) ticks `aluEdge()` on every CPU cycle AND 5 times during each scanline's 40-clock WRAM refresh (not during DMA), and ignores `$4203`/`$4206` re-triggering whenever `alu.mpyctr || alu.divctr` (after clearing/loading `rdmpy`).

## How it could be settled

A real-SNES test ROM sweeping reads of `$4214–$4217` and writes to `$4203`/`$4206` across cycles `1..18` after a trigger, both in clear active scan and across a 4-byte GPDMA, an HDMA line, and scanline midpoint WRAM refresh (`H ≈ 538`).

## Current implementation choice

Follow Mesen2 (`single-source (Mesen2)`): clock the ALU on 65C816 CPU cycles only (paused during DMA/HDMA/refresh), evaluate reads 1 step earlier than writes, and implement Mesen2's busy-write and write-on-last-cycle rules.
