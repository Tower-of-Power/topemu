---
system: coleco
component: "Expansion Module #1 jacks and regional boards"
question: "Which joystick and panel contacts, TIA revision and television clock does each regional adapter actually use?"
impact: medium
impact_note: "controller compatibility, field cadence and colour on the adapter"
filed_from: "[Expansion Module #1](../../crates/top-machine-coleco/src/em1.rs) (issue #2814)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4016 — Expansion Module #1 jacks and regional boards

- **Question** — Does the module ground pin 8 and leave pin 5 available for a paddle exactly as a stock 2600 does? Are the panel bits, TIA delays and clock rates the same on each regional version?
- **Why it matters** — The contacts determine which hand controller buttons work. A different oscillator or TIA revision could change raster effects and audio pitch.
- **What the references say** — The [inventory](../research/coleco/README.md#18-expansion-modules) describes the separate jacks, switches and TIA clone (`single-source`). The [hand controller](../../crates/top-coleco/src/controller.rs) and [Atari jack](../../crates/top-a2600/src/io.rs) specifications agree on direction and fire pins (`consensus`). Neither is a measurement of the adapter. The clock source and Z80 line are [U-4013](U-4013-coleco-expansion-module-1-host-state.md).
- **How it could be settled** — Trace both jacks and switches on identified NTSC and PAL boards. Run a synthetic program that samples SWCHA, SWCHB and all six TIA inputs while the controls change. Measure the colour clock, a WSYNC interval and the first visible colour change after a write.
- **Current implementation choice** — Pair console and adapter by television standard. Use the corresponding 2600 clock, TIA and switch defaults. A hand controller in a module joystick jack supplies directions and left fire. The keypad and right button have no select strobe.
