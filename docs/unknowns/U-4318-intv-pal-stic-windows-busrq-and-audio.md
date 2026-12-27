---
system: intv
component: "PAL STIC and audio"
question: "What are the exact PAL STIC VBLANK window boundaries, BUSRQ hold and deadline lengths, visible border geometry, and audio/colour output differences?"
impact: medium
impact_note: "PAL frame timing, raster border, and audio/colour fidelity"
filed_from: "[Intellivision machine](../../crates/top-machine-intv/src/lib.rs) (#2861)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4318 — PAL STIC windows, BUSRQ cadence, border geometry and audio output

- **Question** — On a 4 MHz / 50 Hz PAL Intellivision (312 lines × 64 machine cycles = 19,968 cycles per frame), what are the exact machine-cycle offsets for the VBLANK register window close, unacknowledged interrupt hold, GROM/GRAM window close, first/row/final BUSRQ hold durations, and row-copy grant deadline? How many border lines and columns are visible on a PAL CRT, and do the PAL colour encoder or audio path differ from NTSC beyond the 4 MHz crystal?
- **Why it matters** — Games that poll STIC windows, rely on tight VBLANK budgets, or use late-BUSRQ row-repeat effects on PAL consoles depend on these cycle boundaries; presentation depends on border geometry and palette.
- **What the references say** — Consensus hardware documentation (`docs/research/intv/hardware.md` §1.1, U-4305) agrees on the 4,000,000 Hz main crystal, 2,000,000 Hz AY-3-8914 input clock, 1,000,000 Hz CP1610 machine cycle, 64 cycles per line, and 312 lines per frame (19,968 cycles, ~50.0801 Hz). The Intellivision Wiki notes that PAL VBLANK interrupt and window timings have not been measured on hardware. jzIntv (`src/stic/stic_timings.h`, `crates/top-stic/src/timing.rs`) supplies provisional estimates (`register_window = 6393`, `interrupt_hold = 6400`, `graphics_window = 7456`, `first_row_offset = 160`, `first_request_hold = 64`, `row_request_hold = 118`, `last_request_hold = 60`, `grant_deadline = 82`). No hardware measurement of PAL border extent, PAL pixel aspect, or PAL-specific AY/Intellivoice analog output was found.
- **How it could be settled** — Run cycle-counting probe cartridges on a real PAL Intellivision to locate the exact register-window close, GRAM-window close, interrupt deassertion, BUSRQ durations, and grant deadline; capture PAL composite video and audio output for border, palette, and level measurements.
- **Current implementation choice** — Use the existing 16 MHz `DomainId::Lynx` reference grid (`IntvTimebase::PAL`: 4 ticks per 4 MHz crystal period, 8 per 2 MHz PSG clock, 16 per 1 MHz CP1610 machine cycle, 1,024 per line, 319,488 per 312-line frame, 1,600 per 10 kHz Intellivoice sample) with `top_stic::timing::Timing::PAL` (jzIntv's provisional cycle table, plan D2). Deliver the same 189 × 240 visible border aperture (24 lines above and below the 192 active lines, leaving 72 blank lines per 312-line field) with the existing STIC palette and 27:20 aspect pending hardware measurements (cf. U-4305, U-4313, U-4314).
