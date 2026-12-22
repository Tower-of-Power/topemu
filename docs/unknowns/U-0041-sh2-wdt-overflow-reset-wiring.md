---
system: 32x
component: "SH-2 WDT on 32X"
question: "On the 32X, is SH-2 watchdog overflow wired to any board reset, or is it contained on-chip?"
impact: low
impact_note: software is forbidden to rely on it
---
# U-0041 — Whether SH-2 WDT overflow reaches the 32X reset tree

- System: `32x`
- Component: SH-2 WDT on 32X
- Impact: **low** — software is forbidden to rely on it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On the 32X, is SH-2 watchdog overflow wired to any board reset, or is it contained on-chip?

## Why it matters

32X applications must not let the WDT generate an internal reset (official). Whether overflow still resets the board decides emulator reset semantics for faulty or diagnostic code, and PicoDrive's timer model was never compared to the manual.

## What the references say

- **docs/research/sh2-deep-dive.md, §6.5 and §9 item 16** — prohibition is `official` (MAR-32); 'Whether an overflow is wired to the board reset is `unknown`.' Saturn WDT use was not surveyed.

- **2026-12-01 note (SH7604 WDT/SCI spec ruling)**. The chip side is now settled from H §12: WDTOVF is asserted, active-low, for 128 φ clocks on every watchdog-mode overflow, whatever RSTE is. The internal reset (RSTE=1) is separate, lasts 512 φ clocks and keeps RSTCSR. [system.md](../../crates/top-core/src/x32/mod.rs), hot-reset paragraph, already cites TI Attachment 1 (`official`) for a board revision that routes the **master's** watchdog output to system reset, and says early development boards lack that correction. This unknown is therefore narrowed to two questions: which retail board revisions carry that routing, and what the resulting system reset clears (U-0205). If that reset reaches the SH-2s' RES pins, H §12.3.1 has RES win and clear WOVF.

## How it could be settled

Document route: 32X service-manual schematics for the reset tree. Hardware confirmation (destructive-class test, low priority): an E1.7 ROM that deliberately lets the WDT overflow and records post-reset state in save RAM. Schedule only after schematic review says the test is safe for the board.

## Current implementation choice

4e-2c exercises early and corrected wiring explicitly in the diagnostic composition. The corrected wire drives MD reset from the master WDTOVF pulse. Retail revision identification and reset retention remain open.
