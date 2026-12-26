---
system: saturn
component: "Raster timing"
question: "Which Saturn blanking edges reach TVSTAT and the SCU on silicon, and how does timer 1 handle coincident or suppressed expiry?"
impact: high
impact_note: "raster effects and interrupt-driven frame loops"
filed_from: "[board timing](../../crates/top-saturn/src/timing.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4802 — Dot and line of the blanking flags and raster interrupts

- **Question** — Does the console separate V-blank-out from TVSTAT clearing by one line? Where are the horizontal flag and line step relative to H-blank-in? Can timer 1 reload on its expiry edge or after a match that timer 0 blocks?
- **Why it matters** — A shifted request moves scroll and colour writes into visible time. A missed reload can skip an entire line.
- **What the references say** — [R-03, blanking and interrupts](../research/saturn/timing.md#blanking-and-interrupts) gives the five vectors, dots, line convention and timer examples. Sega specifies timer order and count ranges (official, S3–S5). Mednafen steps at 347/375 and releases the vertical output one line early (single-source, M2–M4). Ymir steps at 400/432 and clears the vertical flag and output together (single-source, Y2–Y3). MiSTer shifts the HBLANK flag by four dots (single-source, F2). Timer 1 boundary behaviour differs across M4, Y4 and F3.
- **How it could be settled** — Trace sync and interrupt levels alongside repeated TVSTAT reads and HCNT/VCNT latches, accounting for counter jumps and SH-2 entry latency. Compare both widths, standards, field parities and DISP off. Sweep T0C through 0, 1 and the field length. Test T1S at 0, 1 and one line minus one, exactly one line and one line plus one, with and without match gating. Record the first two requests after enabling.
- **Current implementation choice** — Follow Mednafen's blanking edges. Count timer 0 at each H-blank-in after V-blank-out. A running timer 1 that reaches zero on H-blank-in misses that reload because the machine handles raster edges first (T2).
