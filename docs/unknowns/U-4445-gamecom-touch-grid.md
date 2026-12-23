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
- **What the references say** — Three community sources say the panel is read as a grid of 12 x 10 zones. None gives the port lines that drive and sense it, the zone size in pixels, or the reading with two zones pressed.
- **How it could be settled** — A research read of the reference emulator for the port lines, then a test program on a console.
- **Current implementation choice** — `input::zone` divides the 200 x 160 picture evenly into 12 x 10 and reports at most one zone. The port side is not modelled.
