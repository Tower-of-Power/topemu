---
system: gamecom
component: "Clock"
question: "What is the frequency of the Game.com main crystal, which system-clock divider does the firmware select, and when does a written selection take effect?"
impact: high
impact_note: "every rate in the machine: CPU speed, LCD refresh, sound pitch, UART"
filed_from: "[SM8521 peripherals](../../crates/top-sm8521/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4420 — Main crystal and selected system clock

- **Question** — What is the frequency of the Game.com main crystal, which system-clock divider does the firmware select, and when does a written selection take effect?
- **Why it matters** — The family time base is the main oscillator period. Every other rate is a ratio of it.
- **What the references say** — The Sharp data book allows 1.5 to 12 MHz on the sibling parts and uses 11,059,200 Hz in its worked examples. MAME (commit `43299ee947b3`) uses a crystal of 11,059,200 Hz with a fixed divider of two, 5,529,600 Hz, for the core, and half of that for the sound generator. It does not model the clock register, so the divider the firmware selects is not checked. The data book sentence that says when a new selection applies is damaged in the copy read. A 32,768 Hz crystal is implied by the built-in calendar and not confirmed.
- **How it could be settled** — Reading the crystal marking on a board, a frequency measurement on a pin, and the SM8521 datasheet for the switching rule.
- **Current implementation choice** — No frequency constant exists in the code yet; the machine crate will take 11,059,200 Hz as `single-source (MAME)`. `clock::system_clock` decodes the divider and `ClockControl` applies a written selection at once.
