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
- **What the references say** — The Sharp data book allows 1.5 to 12 MHz on the sibling parts and uses 11,059,200 Hz in its worked examples. One encyclopedic summary says "10 MHz" for this console and one listing says "5.5 MHz", which would fit 11,059,200 Hz divided by two. No board photograph or service document was found. The data book sentence that says when a new selection applies (it involves the enable bit and STOP) is damaged in the copy read. A 32,768 Hz crystal is implied by the built-in calendar and not confirmed.
- **How it could be settled** — Reading the crystal marking on a board, a frequency measurement on a pin, and the SM8521 datasheet for the switching rule.
- **Current implementation choice** — No frequency constant exists in the code. `clock::system_clock` decodes the divider and `ClockControl` applies a written selection at once.
