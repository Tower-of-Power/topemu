---
system: channelf
component: "Channel F cartridges with a 2102 RAM"
question: "How are the address, data and read/write lines of the 2102 RAM wired to the two cartridge ports?"
impact: medium
impact_note: "two cartridge boards depend on it"
filed_from: "[RAM board](../../crates/top-channelf/src/ram_board.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4100 — Wiring of the 1-bit RAM boards

**Question** — On the two cartridge boards that carry a 1024 × 1 static RAM, which port bits drive the ten address lines, the data input and the read/write line, which bit returns the data, and what happens when the address on the second port changes while the read/write line still says write?

**Why it matters** — Two released cartridges keep game state in this RAM.

**What the references say** — No document read describes the wiring. MAME (`src/devices/bus/chanf/rom.cpp`, commit `43299ee9`) and FreeChaF (`src/f2102.c`, commit `76c7a84f`) use the same bit assignment, and both store a bit only when the program writes the first port with bit 0 set (consensus; whether the two are independent is not known).

**How it could be settled** — A drawing or a continuity trace of either cartridge board; a test program on a real board that changes the second port while bit 0 stays set.

**Current implementation choice** — The assignment of the references, tabulated in the module header. A bit is stored only on a write to the first port. A read of bit 7 is wired with the port's latch, as for every 3851 input.
