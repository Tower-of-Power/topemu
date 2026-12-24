---
system: gamecom
component: "LCD controller"
question: "What are the line and frame timing and the refresh rate of the Game.com LCD?"
impact: high
impact_note: "frame pacing and every vertical-interrupt loop"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4430 — LCD timing and refresh rate

- **Question** — What are the line and frame timing and the refresh rate of the Game.com LCD?
- **Why it matters** — The picture rate paces the firmware and the titles.
- **What the references say** — MAME (commit `43299ee947b3`) refreshes at about 59.73 Hz with one interrupt for each picture and computes a rate from the two timing registers with a formula its comments call preliminary. It reports `07h` and `27h` as the only values software writes to them. The panel is scanned by columns.
- **How it could be settled** — The SM8521 datasheet for the formula and a measurement on a console.
- **Current implementation choice** — `top_sm8521::lcd::LcdControl` keeps the registers and does not interpret the timing bits.
