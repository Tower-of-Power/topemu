---
system: pcfx
component: "HuC6261"
question: "At which point of a line or field does the HuC6261 take each register, including the dot clock, the VDC combine bits and the VDC palette offsets?"
impact: medium
impact_note: raster effects
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1741 — HuC6261 register latch points

- **Question** — At which point of a line or field does the HuC6261 take each register, including the dot clock, the VDC combine bits and the VDC palette offsets?
- **Why it matters** — Split-screen palette, priority and dot-clock effects move by a line when this is wrong.
- **What the references say** — The manual says plane enables, offsets, priorities, keys and cellophane settings apply from the next horizontal display period, and the other CR fields from the next vertical period (official). The reference takes the mixer registers and the dot clock at the start of each display period and reads the combine bits and VDC offsets when it composes the VDC line (ref). The second emulator takes them at the end of HSYNC, citing one retail title (game, reported). Pinned citations are in the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs).
- **How it could be settled** — Write each register at swept positions of a line on a console and film the first affected line.
- **Current implementation choice** — Mixer registers and dot clock at clock 0, combine bits and VDC offsets at clock 1024, DCC at raster 0.
