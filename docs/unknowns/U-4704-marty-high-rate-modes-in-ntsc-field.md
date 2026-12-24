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

**What the references say** — the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) proves that the field, vertical sync and its interrupt keep NTSC timing in 39 modes. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) shows every other controller line for a whole television line and starts the controller 22 lines into the field; it also shows palette writes lower than the counters say, by a fitted amount. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/marty_video_out.sv`) disagrees with Geartowns: it averages two adjacent lines for each television line of a 400-line picture, and reduces a 480-line picture by 6:5 with three weighted lines, to 200 lines a field. Its first picture line is field line 38 for both. It gives no source for these filters.

**How it could be settled** — Photographs of the mode cards of the public test discs on a real console, and a test that changes a colour at a known line.

**Current implementation choice** — The reference emulator's placement: the counters start 22 television lines into the field and stop with it, so the last 17 lines of a field of a 480-line picture fall past its end in the status register. The picture still has them. A palette write in a high-rate mode with the 31 kHz dot clock shows 17 television lines below the counters, the number that the reference fits; with it, the last line of a 480-line picture is also the last line of the field. This suggests that the console shows the whole picture that much earlier than its counters say, so the output places it there: a 480-line picture stands on television lines 22 or 23 to 262 of a field, and its last line is given whole though the field ends in the middle of it. Even fields show the even lines of the controller, which is a guess. A line rate of 23 600 Hz or more counts as a high one. See `Crtc::raster` in `crates/top-marty/src/video/crtc.rs`.
