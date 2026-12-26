---
system: saturn
component: "Clock generator"
question: "Which PLL ratios produce the nominal Saturn clocks, especially the 320-to-352 ratio on NTSC and PAL?"
impact: medium
impact_note: "frame rate, audio and video drift over long sessions"
filed_from: "[board timing](../../crates/top-saturn/src/timing.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4800 — Exact rationals of the Saturn system clocks

- **Question** — Does the physical clock generator keep the same line period in both widths (61/65 frequency ratio)? Which reference crystal and dividers account for the absolute frequencies on each standard?
- **Why it matters** — A different line rate changes frame pacing and drift against the independent audio clock.
- **What the references say** — [R-03, system clocks](../research/saturn/timing.md#system-clocks) pins the sources. The SMPC manual's rounded rates support 61/65, while the VDP1 manual prints lower 320 rates (official, S1–S2). Mednafen uses 61/65 with a rounded NTSC time base (single-source, M1). Ymir uses 15/16 (single-source, Y1). Neither establishes the physical PLL circuit.
- **How it could be settled** — Measure the system clock, reference crystal and horizontal sync together before and after a width change on identified NTSC and PAL boards. A 15/16 ratio lengthens a 320 line by 1/975. Check the absolute ratios against the generator data sheet and board straps.
- **Current implementation choice** — Keep the derived NTSC 352 rate of 315/11 MHz and PAL 352 rate of 28.4375 MHz. Scale each by 61/65 for 320 (T1).
