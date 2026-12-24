---
system: marty
component: "Sprite"
question: "Does register 6 of the sprite engine hold bit 3, and what does it do?"
impact: low
impact_note: "a program that reads the register back; no known effect on the picture"
filed_from: "[#3776](https://github.com/Tower-of-Power/topemu/issues/3776)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4742 — Bit 3 of sprite register 6

**Question** — Does register 6 of the sprite engine hold bit 3, and what does it do?

**Why it matters** — A program that reads the register back sees the difference. No effect on the picture is known.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/video/sprite.h`, `sprite.cpp`) holds bits 7 and 3 and gives them in bits 4 and 0; only bit 7 has an effect. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_sprite.sv`) holds bit 7 only. The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) use bit 7 only.

**How it could be settled** — A test that writes `08h` to the register, reads it back, and compares the picture with the engine on and off.

**Current implementation choice** — As in Geartowns: the bit is held, reads back in bit 0 and does nothing. See `crates/top-marty/src/sprite.rs`.
