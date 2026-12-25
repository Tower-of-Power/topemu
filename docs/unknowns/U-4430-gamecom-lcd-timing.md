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
- **What the references say** — Sharp's SM8521 data sheet (pp. 37, 38): a line takes 40 or 50 clocks by the line size, of main/2 to main/16, times the horizontal timing plus one; a picture is its lines plus the blank lines; with no blank lines there is no LCD interrupt. At `07h` and `27h`, the only values MAME (commit `43299ee947b3`) has seen software write, that is 200 lines of 160 dots, 7 blank lines and 83.5 Hz at 11.0592 MHz. MAME computes another rate with a formula its comments call preliminary, and starts near 59.73 Hz. The data sheet does not say at which moment of the blank the interrupt is requested, or whether the controller runs with the display off.
- **How it could be settled** — A measurement of the refresh rate on a console.
- **Current implementation choice** — `LcdControl::advance` follows the data sheet. The interrupt comes when the blank begins (`inferred`), and the controller runs with the display off, as in MAME.
