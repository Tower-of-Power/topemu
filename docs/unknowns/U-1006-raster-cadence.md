---
system: tdo
component: "Raster and VINT parity timing"
question: "What are the full/half-line lengths, counter phase and field-dependent VINT behavior on each encoder revision?"
impact: high
impact_note: "sets scanout period, field boundaries, game pacing and the line-local offset limit"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1006 — Raster and VINT parity timing

- **Question** — What are the full/half-line lengths, counter phase and field-dependent VINT behavior on each encoder revision?
- **Why it matters** — Sets scanout period, field boundaries, game pacing and the line-local offset limit.
- **What the references say** — The FZ-1 US guide gives 780 output pixel times per NTSC line (official). Opera uses 263/312 whole rows for NTSC/PAL and raises both VINT compares. MAME uses 263/313 and drives VINT1 in its scan callback. Community notes report conflicting parity restrictions (single-source). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Capture HSYNC, VSYNC, video clock and FIQ for both parities with VINT0 and VINT1 at several distinct lines. Include progressive strap variants and PAL.
- **Current implementation choice** — The board module is a documentation stub. Use exact nominal interlaced profiles for the ADR range calculation and keep emulator raster schedules as named comparisons.
