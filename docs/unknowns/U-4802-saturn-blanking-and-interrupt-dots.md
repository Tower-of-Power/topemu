---
system: saturn
component: "Raster timing"
question: "At which dot and line does each Saturn blanking flag change and each SCU raster interrupt occur?"
impact: high
impact_note: "raster effects and interrupt-driven frame loops"
filed_from: "[board timing](../../crates/top-saturn/src/timing.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4802 — Dot and line of the blanking flags and raster interrupts

- **Question** — At which dot do VBLANK and HBLANK in TVSTAT change, and at which dot does the SCU raise V-blank-in, V-blank-out, H-blank-in, timer 0 and timer 1 relative to those edges?
- **Why it matters** — Software changes scroll and colour registers in the horizontal blanking interval. An interrupt some dots early or late moves the change into the visible line.
- **What the references say** — The VDP2 manual gives the size of the active area. The SCU manual and its final specifications (ST-210, item 30) order timer 0 against V-blank-out and H-blank-in. None gives a dot number (official for the order, unknown for the dots). Mednafen steps the line counter and VBLANK at horizontal sync, dot 347 or 375 of the line, and raises HBLANK after the last active dot; its blanking output to the SCU falls one line before the VBLANK flag (reading of its source).
- **How it could be settled** — A console program that polls TVSTAT and latches HCNT and VCNT at each interrupt.
- **Current implementation choice** — `top-vdp2` uses the dots of the reference (crate header, quirk 8). The machine raises the SCU inputs at those dots: H-blank-in at the first rise of HBLANK in a line, and V-blank-in and V-blank-out where the blanking output changes. The slave has the levels of the two signals.
