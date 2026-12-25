---
system: gamecom
component: "Touch panel"
question: "How does the Game.com read its touch panel: zone count, zone geometry, scan lines and the result with two zones pressed?"
impact: high
impact_note: "the launcher and several built-in applications are touch-driven"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4445 — Touch grid scan

- **Question** — How does the Game.com read its touch panel: zone count, zone geometry, scan lines and the result with two zones pressed?
- **Why it matters** — The firmware menu is operated with the stylus.
- **What the references say** — MAME (commit `43299ee947b3`) divides the picture into squares of 16 pixels: 10 rows and 13 columns, the last one half covered by the picture. The homebrew kit (`GameComHDK`, commit `35daac567849`) numbers the touch codes as row times 13 plus column plus 1, which agrees. Three community sources say 12 x 10. The reference selects one column at a time and gives no reading for two columns or for a press on a border.
- **How it could be settled** — A test program on a console.
- **Current implementation choice** — `input::zone` gives the square under the stylus, and `input::sense` drives its row line while its column is selected. One zone is pressed at a time.
