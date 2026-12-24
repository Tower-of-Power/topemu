---
system: marty
component: "Sound"
question: "Does a read of port 04D8h right after a data write to the FM chip already show the busy flag?"
impact: low
impact_note: "software that polls the flag once, straight after a write, could lose the register write"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4739 — FM busy flag right after a write

**Question** — Does a read of port `04D8h` right after a data write to the FM chip already show the busy flag?

**Why it matters** — A program that finds the chip free writes the next address, and an address write cancels a register write that the chip has not stored yet.

**What the references say** — The die-derived model of the chip in `crates/top-opn2` samples a write at the end of a slot of six clocks and shows the flag after the next slot, so 0.75 to 1.5 µs after the write at 8 MHz. On the console a port read ends about 1.2 µs after a port write that comes just before it, by the wait table of Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/system/machine_profiles.h`). Geartowns itself sets the flag with the write (`src/audio/ym3438.cpp`).

**How it could be settled** — The public hardware test 3.3 records the first status read after a write (`disc3-sound-cd/t33_ym.c`); its result on a real console answers the question if it repeats the read at many offsets.

**Current implementation choice** — The behaviour of the chip model, without a correction on the board. See `crates/top-marty/src/fm.rs`.
