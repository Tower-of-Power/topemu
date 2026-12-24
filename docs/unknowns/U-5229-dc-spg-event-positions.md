---
system: dc
component: "Holly sync generator"
question: "At which clock of the line do the VBlank interrupts fire, how long is each interlaced field, and when do SPG register writes act?"
impact: medium
impact_note: "raster effects, light-gun code, video mode changes"
filed_from: "[Holly sync generator](../../crates/top-holly/src/spg.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5229 — Sync generator event positions

- **Question** — (1) The clock within the line where the VBlank-in and VBlank-out interrupts are raised. (2) How the half line of an interlaced field shows in the line counter: does each field have 262.5 lines, and where does the counter restart? (3) What HBlank interrupt mode 1 does with compare value 0, and what mode 3 does. (4) Whether writes to the SPG registers act at once or at the next line or field. (5) The polarity and position of the sync bits in `SPG_STATUS`.
- **Why it matters** — A program that waits for a line, or changes registers in an interrupt handler, sees the difference. Points 2 and 4 decide the picture position after a mode change.
- **What the references say** — The *Dreamcast / Dev.Box System Architecture* register list gives the fields and not these details (*official*, for the fields). The mode table in KallistiOS, `video.c`, programs 525 or 625 lines per interlaced frame, blanking positions in frame lines and interrupt positions in field lines (*single-source*, medium).
- **How it could be settled** — Re-read the SPG section of the document. Then a test program on hardware that samples `SPG_STATUS` and a timer in a tight loop around each interrupt, in progressive and interlaced modes.
- **Current implementation choice** — VBlank interrupts at clock 0 of their line; fields of 263 and 262 whole lines; mode 1 with compare value 0 and mode 3 raise nothing; writes act at once; sync bits active high from clock 0 and line 0.
