---
system: marty
component: "Video"
question: "What do the FM-R registers CFF80h, CFF82h, CFF83h, CFF86h, CFF94h and CFF99h read on a console?"
impact: low
impact_note: "a program that waits for horizontal sync at CFF86h, or that changes one bit of a register it reads first"
filed_from: "[#3771](https://github.com/Tower-of-Power/topemu/issues/3771)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4743 — Reads of the FM-R display registers

**Question** — What do the FM-R registers `CFF80h`, `CFF82h`, `CFF83h`, `CFF86h`, `CFF94h` and `CFF99h` read on a console? For `CFF86h`: is bit 7 one or zero in horizontal sync?

**Why it matters** — A program that waits for horizontal sync at `CFF86h` would wait for the wrong part of the line. A program that reads a register, changes a bit and writes it back would change the other bits.

**What the references say** — The two references differ, and neither cites a measurement.

| Register | Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/video/video.cpp`) | FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_vram_ctrl.sv`) |
|---|---|---|
| `CFF80h` | `FFh` | the value written |
| `CFF82h` | `FFh` | the value written |
| `CFF83h` | bit 4 only | the value written |
| `CFF86h` bit 7 | zero in horizontal sync | one in horizontal sync |
| `CFF94h` | `80h`: the second level of kanji is present | `FFh` |
| `CFF99h` | `FFh` until port `FDA4h` switches the readback on, then bit 0 only | the value written |

The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc2-video/t24_crtc.c`) record both syncs of `CFF86h` beside those of port `FDA0h` and ask for no value.

**How it could be settled** — The step "FR AND CFF86H SYNCS" of that test on a console, and a test that writes each register and reads it back.

**Current implementation choice** — As in Geartowns. The readback of port `FDA4h` is not there yet. See `crates/top-marty/src/video/planes.rs` and `Memory::peek_font_register` in `crates/top-marty/src/memory.rs`.
