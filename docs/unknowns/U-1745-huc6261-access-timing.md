---
system: pcfx
component: "HuC6261"
question: "What does a palette access during the display period show on screen, and exactly when do the status raster number and display bit change?"
impact: low
impact_note: visible dots and tight polling loops
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1745 — HuC6261 palette access and status timing

- **Question** — What does a palette access during the display period show on screen, and exactly when do the status raster number and display bit change?
- **Why it matters** — Raster-polling loops and games that write the palette mid-line can differ.
- **What the references say** — The manual warns that palette access during display makes noise (official). The second emulator reports from a console a single dot of the written colour, and places the raster change later than the reference (console, reported). The reference shows no noise and changes the raster number 48 clocks after horizontal blank starts (ref). Pinned citations are in the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs).
- **How it could be settled** — Console tests that write the palette at known positions and time status reads.
- **Current implementation choice** — No noise; the raster number changes at clock 1072.
