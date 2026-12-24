---
system: marty
component: "Sprite"
question: "Do the low memory windows, DMA and the fetch of the layers hold the sprite engine back, and by how much?"
impact: low
impact_note: "the end of a long sprite transfer is up to a few percent early or late"
filed_from: "[#3779](https://github.com/Tower-of-Power/topemu/issues/3779)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4749 — Other accesses that slow the sprite engine down

**Question** — Do the low memory windows, DMA and the fetch of the layers hold the sprite engine back, and by how much?

**Why it matters** — A transfer that ends later may miss the start of the next field, and then the picture stays for one more field.

**What the references say** — The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc5-pass-fail/c29_sprite.c`, `disc2-video/t29_sprite.c`) have limits for loops of processor accesses to the linear windows of video memory and to sprite memory, and time transfers in several display modes without a limit for them. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/video/video.cpp`, `src/system/memory.cpp`, `machine_profiles.h`) does not count the windows of the first megabyte. It adds a delay for each byte that the layers fetch, 190/65536 of a clock at 15 kHz and 1000/65536 at 24 and 31 kHz, and says that this is fitted to the tests. It counts processor cycles only, not DMA. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_sprite.sv`) gives every entry the same time and waits only for its own memory.

**How it could be settled** — The test of the processor loads, with loops on the low windows and with a DMA transfer into video memory, and limits for the display modes.

**Current implementation choice** — As in Geartowns: processor cycles on the linear windows of video memory and on sprite memory count, and so does each byte that the layers fetch, at the end of its line. The low windows and DMA cost nothing. Still open are those two, and the cost of the fetch in each display mode, which rests on that one fit. See `crates/top-marty/src/sprite.rs` and `Crtc::next_fetch` in `crates/top-marty/src/video/crtc.rs`.
