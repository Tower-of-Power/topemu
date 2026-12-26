---
system: coleco
component: "Super Game Module sound"
question: "What clock does the module's AY-3-8910 get, and at what level is it mixed with the console's sound chip?"
impact: medium
impact_note: "pitch and balance of module music"
filed_from: "[top-coleco](../../crates/top-coleco/src/sgm.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4002 — Clock input and mix level of the Super Game Module sound chip

- **Question** — What clock does the module's AY-3-8910 get, and at what level is it mixed with the console's sound chip?
- **Why it matters** — The clock sets the pitch of every note; the level sets the balance against the console's own sound.
- **What the references say** — The ports are documented. Neither the clock nor the mix was found in the documents read. Half the processor clock (1.7897725 MHz) is the usual choice for this chip.
- **How it could be settled** — The vendor's technical notes, the reference emulators, or a recording of a known tone.
- **Current implementation choice** — `AY_INPUT_TICKS` is two processor clocks. A full-scale AY channel contributes the same peak level as a full-scale console PSG channel. The machine integrates the mono sum on the 48 kHz grid.
