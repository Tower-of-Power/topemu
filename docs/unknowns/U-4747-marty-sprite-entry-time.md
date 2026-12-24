---
system: marty
component: "Sprite"
question: "When in the time of an entry does the sprite engine read it, take the offsets and draw its pixels?"
impact: low
impact_note: "a sprite cut in two, or late by an entry, when a program changes it while it is drawn"
filed_from: "[#3777](https://github.com/Tower-of-Power/topemu/issues/3777)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4747 — When a sprite entry is drawn

**Question** — When in the time of an entry does the sprite engine read it, take the offsets and draw its pixels?

**Why it matters** — A program that changes the index, a pattern or the offsets during a transfer sees the change in other pixels.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/video/sprite.cpp`, `sprite.h`) reads the entry when its time starts, waits for 25/256 of that time, and spreads the 256 pixels evenly over the rest; a write to the offsets moves the pixels still to come. Its comment says that the wait was fitted to a Marty whose offsets changed while an entry was drawn, but gives no numbers. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_sprite.sv`) takes the entry and the offsets once, draws as fast as its memory allows and then waits for the end of the time. The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) measure the time of whole entries only.

**How it could be settled** — A test that changes the offsets at a known time of a transfer, over many transfers, and reads back where the sprite is cut.

**Current implementation choice** — As in Geartowns. See `crates/top-marty/src/sprite.rs`.
