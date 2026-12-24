---
system: marty
component: "Sprite"
question: "What do the low two bits of the pattern number do in a direct colour sprite?"
impact: low
impact_note: "wrong pixels in a direct colour sprite whose pattern number is not a multiple of four"
filed_from: "[#3777](https://github.com/Tower-of-Power/topemu/issues/3777)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4748 — The number of a direct colour pattern

**Question** — What do the low two bits of the pattern number do in a direct colour sprite?

**Why it matters** — A direct colour pattern has 512 bytes, four times the unit of the number. A program can still give a number between two of them.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/video/sprite.cpp`) ignores the low two bits. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_sprite.sv`) starts the pattern at the number times 128 whatever the number is, and wraps at the end of sprite memory. The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) use multiples of four.

**How it could be settled** — A test that draws one direct colour pattern with four numbers in a row and reads the half back.

**Current implementation choice** — As in Geartowns: the bits are ignored. See `crates/top-marty/src/sprite/entry.rs`.
