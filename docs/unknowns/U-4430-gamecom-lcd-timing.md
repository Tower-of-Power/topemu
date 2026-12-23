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
- **What the references say** — No document read gives a number. The LCD controller is inside the SM8521, whose datasheet was not obtained. There is one panel and no television standard.
- **How it could be settled** — The SM8521 datasheet for the formula, the reference emulator for the values the firmware programs, and a measurement on a console.
- **Current implementation choice** — Not modelled. The board crate holds only the picture size.
