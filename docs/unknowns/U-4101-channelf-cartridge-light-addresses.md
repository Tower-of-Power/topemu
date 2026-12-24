---
system: channelf
component: "Channel F cartridge with a 3853, RAM and a light"
question: "Which writes switch the light of the 3853 cartridge board on and off?"
impact: low
impact_note: "an indicator light only"
filed_from: "[3853 board](../../crates/top-channelf/src/smi_board.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4101 — Addresses of the cartridge light

**Question** — Which addresses, and which data, switch the light on the cartridge board with a 3853 and RAM? How much of each address does the board decode?

**Why it matters** — The light shows that the program is thinking. Nothing a program can read depends on it.

**What the references say** — A write in the `3800` block changes the light (secondary, from homebrew documentation). ChannelFHawk (`Cart/MapperSCHACH.cs:32`, commit `b4775057`) turns it off on a write to exactly `3800` and on at exactly `8000`, whatever the data (single source). MAME does not model it.

**How it could be settled** — A photograph or trace of the board's decoder; watching the light while a test program writes to each block.

**Current implementation choice** — Off at `3800`, on at `8000`, data ignored.
