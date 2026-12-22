---
system: pcfx
component: "HuC6271 (RAINBOW)"
question: "At what rate does the chip request stream bytes during its 16-raster window, how large is its buffer, and can a strip be shown partly decoded?"
impact: medium
impact_note: "K-BUS contention and late strips"
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1740 — Rainbow input pacing and partial output

- **Question** — At what rate does the chip request stream bytes during its 16-raster window, how large is its buffer, and can a strip be shown partly decoded?
- **Why it matters** — KRAM contention with the CPU and the fate of very large strips depend on it.
- **What the references say** — The manual says decoding one strip takes 16 rasters and the HuC6272 starts 16 rasters ahead (official). The reference decodes a whole block at the start of its window (ref). The second emulator reports console measurements of contention that is strongest at the start of a strip (console, reported). Pinned citations are in the [HuC6271 specification](../../crates/top-huc6271/src/lib.rs).
- **How it could be settled** — Time CPU KRAM accesses against streams of different strip sizes.
- **Current implementation choice** — Decode the block at window start; pacing and contention belong to the KING timing model.
