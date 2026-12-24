---
system: intv
component: "NTSC colour output"
question: "What are the hue, saturation and level of the sixteen colours an NTSC console puts out?"
impact: low
impact_note: "colours close to a real console, not exact"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4313 — NTSC colour output: ntsc palette

- **Question** — What are the hue, saturation and level of the sixteen colours an NTSC console puts out?
- **Why it matters** — Colours are close to a real console, not exact.
- **What the references say** — The Intellivision Wiki and MAME give the same sixteen RGB values. The wiki takes them from jzIntv and says they are not canonical, so the agreement is one opinion, not two measurements.
- **How it could be settled** — Capture the composite output of a console showing all sixteen colours and measure level, amplitude and phase against the colour burst.
- **Current implementation choice** — The published values, in one table (`crates/top-stic/src/palette.rs`).
