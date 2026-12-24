---
system: marty
component: "Video"
question: "Does the console have the register readback of port FDA4h, and what do the registers behind it read?"
impact: low
impact_note: "a program that switches the readback on to save and restore the display registers"
filed_from: "[#3896](https://github.com/Tower-of-Power/topemu/issues/3896)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4751 — Register readback through port FDA4h

**Question** — Does the console have the switch at port `FDA4h`? With it on, what do port `FDA2h` and the FM-R registers `CFF88h`, `CFF99h`, `CFF9Ch`, `CFF9Dh` and `CFF9Eh` read, does a write to `CFF9Eh` set the row of the font port, and does a processor reset clear the switch?

**Why it matters** — A program that saves the display registers through the readback and restores them later would restore wrong values.

**What the references say** — Only Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/video/video.cpp`, `src/system/machine_profiles.h`) has the readback, for some models, the console among them. It cites no measurement. Its switch is off at power-on and a processor reset keeps it. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`) has no port `FDA4h`. The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc1-cpu-board/t11_census.c`) read ports `FDA2h` and `FDA4h` in a survey of selected ports; we found no published result.

**How it could be settled** — That survey on a console. Then a test that writes each register, reads it back with the switch off and on, and reads port `FDA4h` after a processor reset.

**Current implementation choice** — As in Geartowns. See `Output::readback` in `crates/top-marty/src/video/output.rs`, `Planes::read_register` in `crates/top-marty/src/video/planes.rs` and `Memory::peek_font_register` in `crates/top-marty/src/memory.rs`.
