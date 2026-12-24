---
system: wswan
component: "Video"
question: "When are the sprite table base, first sprite and sprite count registers sampled, what does a count of zero do, and does first + count wrap past entry 127?"
impact: resolved
impact_note: "answered by the reference emulator; sprites drawn from the wrong slice for one frame after a change"
filed_from: "[top-wswan](../../crates/top-wswan/src/video/sprite.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4363 — Sampling of the sprite registers

**Question** — When are the sprite table base, first sprite and sprite count registers sampled, what does a count of zero do, and does first + count wrap past entry 127?

**Why it matters** — Programs change the sprite slice during the frame; sampling at the wrong moment shows or hides sprites for a frame.

**What the references say** — The WSdev wiki ("Display/Sprites", https://ws.nesdev.org/wiki/Display/Sprites, single-source) says the 512-byte table is copied into the chip at line 144, one word per clock, and that the next frame draws from the copy. It gives the count range as 1 to 128. It does not say whether ports 0x04, 0x05 and 0x06 are latched with the copy or read live, what a count of zero does, or whether the slice wraps. The "Frame timing" page (https://ws.nesdev.org/wiki/Frame_timing) marks its fetch table as possibly off by one clock and leaves lines unfinished.

**What the reference emulator does** — `single-source (Mesen2)`. The count is latched at clock 0 of line 144. The table base and the first sprite are not latched: they are read again for each word during the 256 clocks of the copy, so a write in the middle takes effect for the rest. The slice wraps inside the 512 bytes of the table `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:299-310`. Inside a line, the horizontal timer counts at clock 224; the line number, the line match, vertical blank and its timer change together at the end of the line `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.h:91-118`, `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:59-105`. The registers of the screens and windows are latched at that moment too, the line is composed at clock 224, and its colours are looked up during the next line. A latched count of zero draws no sprite `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:130-146`.

**How it could be settled** — A test program that changes each register at a known line and reports which sprites appear, plus the sprite tests of the public FPGA core.

**Current implementation choice** — `top_wswan::video::beam` follows the reference in all of this, and `select_line` chooses nothing for a count of zero. One difference: the layers see the RAM and the sprite enable bit as they are at the end of the processor step that reaches clock 224.
