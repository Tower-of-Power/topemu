---
system: a7800
component: frame timing
question: "Does MARIA time frames while disabled, and how is the interval at the 2600 lock cut?"
impact: medium
impact_note: "determinism contract, ADR #612"
filed_from: "[Atari 7800 board specification](../../crates/top-core/src/a7800/board.rs) (S-A78-BUS #577) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1824 — MARIA timing while disabled and the cut at the 2600 lock

- **Question** — Do MARIA's line and frame counters run while bit 1 is clear (before the BIOS enables MARIA and after the 2600 lock), and how should the emulator close the frame interval that is open at the lock?
- **Why it matters** — It fixes `MSTAT` at cold boot, the first frame boundary and the deterministic frame-cut convention across the switch.
- **What the references say** — A7800, MAME, ProSystem and js7800 keep vertical timing running from power-on. The MiSTer core holds MARIA's video timing in reset while MARIA is disabled. No emulator read implements the hand-off except as two separate machines. A frame cut is an emulator convention; the hardware has none. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — Capture sync from a console at power-on and across the lock; for the cut convention, the family ADR (#612) chooses and tests it.
- **Current implementation choice** — Counters run from power-on for `MSTAT`. At the lock no MARIA edge is awaited: the open interval continues under the TIA `VSYNC` detector of ADR-0020, started low and unarmed, with its 675-line forced cut.
