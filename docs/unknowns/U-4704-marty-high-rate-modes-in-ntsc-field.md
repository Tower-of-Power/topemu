---
system: marty
component: "Video"
question: "How does the console place a 24 or 31 kHz mode inside its fixed NTSC field: which controller line each television line shows, where the picture starts, and what happens when the programmed total does not fit?"
impact: high
impact_note: "wrong position, height or raster effects in 640 × 480 and 640 × 400 modes"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4704 — 24 and 31 kHz modes on the television output

**Question** — How does the console place a 24 or 31 kHz mode inside its fixed NTSC field: which controller line each television line shows, where the picture starts, and what happens when the programmed total does not fit?

**Why it matters** — Wrong position, height or raster effects in 640 × 480 and 640 × 400 modes.

**What the references say** — the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) proves that the field, vertical sync and its interrupt keep NTSC timing in 39 modes. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) shows every other controller line for a whole television line and starts the controller 22 lines into the field; it also shows palette writes lower than the counters say, by a fitted amount.

**How it could be settled** — Photographs of the mode cards of the public test discs on a real console, and a test that changes a colour at a known line.

**Current implementation choice** — The reference emulator's placement.
