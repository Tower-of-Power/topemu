---
system: wswan
component: "Video"
question: "When are the sprite table base, first sprite and sprite count registers sampled, what does a count of zero do, and does first + count wrap past entry 127?"
impact: medium
impact_note: "sprites drawn from the wrong slice of the table for one frame after a change"
filed_from: "[top-wswan](../../crates/top-wswan/src/video/sprite.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4363 — Sampling of the sprite registers

**Question** — When are the sprite table base, first sprite and sprite count registers sampled, what does a count of zero do, and does first + count wrap past entry 127?

**Why it matters** — Programs change the sprite slice during the frame; sampling at the wrong moment shows or hides sprites for a frame.

**What the references say** — The WSdev wiki ("Display/Sprites", https://ws.nesdev.org/wiki/Display/Sprites, single-source) says the 512-byte table is copied into the chip at line 144, one word per clock, and that the next frame draws from the copy. It gives the count range as 1 to 128. It does not say whether ports 0x04, 0x05 and 0x06 are latched with the copy or read live, what a count of zero does, or whether the slice wraps. The "Frame timing" page (https://ws.nesdev.org/wiki/Frame_timing) marks its fetch table as possibly off by one clock and leaves lines unfinished.

**How it could be settled** — A test program that changes each register at a known line and reports which sprites appear, plus the sprite tests of the public FPGA core.

**Current implementation choice** — `select_line` takes first and count as arguments, chooses nothing for a count of zero and wraps the slice at 128 entries. The caller samples the registers with the table copy at line 144 until measured.
