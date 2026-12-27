---
system: gamecom
component: "Keys"
question: "Which port and bit does each Game.com key drive, and which of Power, Reset, Sound, Volume and Contrast reach the microcomputer?"
impact: high
impact_note: "all input"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4446 — Key matrix

- **Question** — Which port and bit does each Game.com key drive, and which of Power, Reset, Sound, Volume and Contrast reach the microcomputer?
- **Why it matters** — No key works until the mapping is known.
- **What the references say** — MAME (commit `43299ee947b3`) selects with P2 and P1 bits 7..2 and senses on P0 and P1 bits 1..0, all active low. Line 15 selects up, down, left, right, menu, pause, sound, A, B and C. With no line selected the first two sense lines are the power key and D. It gives no reading for several selected lines: the ports then keep their last value. It ignores the direction of the ports, which Sharp's SM8521 data sheet (p. 29) makes programmable in pairs of pins.
- **Conflicting labels** — At that revision, `src/mame/tiger/gamecom.cpp:72-74` calls the first idle key Reset while `src/mame/tiger/gamecom_m.cpp:190-203` identifies Power. Only P00 and P01 are refreshed on the idle P0 read in that model. Whether any other P0 bits retain the previous scan on hardware is unknown.
- **How it could be settled** — Trace the two switches to the chip. After selecting a held A key, release all selects and sample P07 again. Test the same sequence with a touch column and the key group selected together.
- **Current implementation choice** — `input::sense` follows this map. A line selects only while its port control bits make it an output. With several lines low it joins the groups as wires would (`inferred`).
