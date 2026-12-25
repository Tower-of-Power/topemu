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
- **What the references say** — Sharp's SM8521 data sheet draws the main clock at 11.0592 MHz (p. 18) and rates the part to 10 MHz (p. 6). Sharp's sibling SM8504/SM8506 data sheet (p. 70) states that 11.0592 MHz is the standard clock for its UART baud-rate table (600 to 38,400 bps). MAME (commit `43299ee947b3`) uses a crystal of 11,059,200 Hz with a fixed divider of two for the core. The sub oscillator is 32,768 Hz. A new selection counts when STOP runs with the speed-change bit set, and not when the register is written (p. 19). MAME does not model the clock register, so the divider the firmware selects is not checked.
- **How it could be settled** — Reading the crystal marking on a board, and running the firmware for the divider.
- **Current implementation choice** — `clock::MAIN_CLOCK_HZ` is 11,059,200 Hz, and ADR-0052 builds the family time base on it. `ClockControl::stop` applies a selection. The change is immediate; the data sheet gives no delay for it.
