---
system: marty
component: "CD"
question: "When do ports 04CCh and 04CDh give subcode, do they give the two sync symbols, and what clears their flags?"
impact: low
impact_note: "a program that reads the subcode itself instead of asking the drive for the position"
filed_from: "[#3793](https://github.com/Tower-of-Power/topemu/issues/3793)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4750 — CD subcode ports

**Question** — When do ports `04CCh` and `04CDh` give subcode, do they give the two sync symbols of a frame, and what clears their flags?

**Why it matters** — A program can read the subcode itself, for graphics or for the position. It finds the start of a frame by the sync symbols or by the gap in their place.

**What the references say** — The databook gives the bits: a waiting symbol, an overrun, and the symbol from channel P in bit 7 down. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/cdrom/cdrom.cpp`) has no subcode and reads both ports as zero. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/cdrom/towns_cdc.sv`) keeps the newest symbol, and a read of `04CDh` clears both flags. The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc3-sound-cd/t312_play.c`) record both ports while audio plays, but publish no result.

**How it could be settled** — That test on a console: the values seen, and the times when port `04CCh` changes. Then the same during a read of data, in a pause and after a stop.

**Current implementation choice** — Only a play gives subcode, also over the silent data after the audio; a read of data gives none. The 98 symbols of a frame are spread evenly over it; the first two are the syncs and do not show. The newest symbol stays, and a read of `04CDh` clears both flags. A pause holds the symbols, and a stop or a reset of the controller keeps the last one and its flags. See `crates/top-marty/src/cd/subcode.rs`.
