---
system: pcfx
component: "HuC6261"
question: "What is the horizontal phase of the VDC picture against the KING and RAINBOW pictures at each dot clock, and how does the half-dot shift of DCC 3 move and mask the picture?"
impact: low
impact_note: "sub-dot alignment"
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1743 — VDC to KING horizontal phase and half-dot shift

- **Question** — What is the horizontal phase of the VDC picture against the KING and RAINBOW pictures at each dot clock, and how does the half-dot shift of DCC 3 move and mask the picture?
- **Why it matters** — It decides alignment of overlaid layers and the look of the half-dot mode.
- **What the references say** — The reference aligns all three at the start of the display period, adds eight dots between HSYNC and HDS, and does not model the half-dot shift (ref). The second emulator reports from a console that alternate lines move by half a dot, the pattern alternating by field, with the leftmost half dot masked (console, reported). Pinned citations are in the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs).
- **How it could be settled** — Capture fine vertical patterns from all three sources at both dot clocks, and in DCC 3.
- **Current implementation choice** — The VDC picture starts at the reference's clock: HDS begins eight dots after HSYNC is released, so `HSR = 0202` at 5 MHz lands on KING dot 0. The BIOS menu and three games are centered that way. For the HuC6273, HSYNC falls at clock 1097 (5 MHz) or 1098 (7 MHz), inferred from the official EHB values. No half-dot shift. The dot divider counts from reset and a dot clock change keeps the clocks left to the next dot. At 7 MHz a last dot that arrives after clock 1024 is replaced by the one before it.
