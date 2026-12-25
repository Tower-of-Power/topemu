---
system: cd32
component: "CD drive clock"
question: "Which oscillator clocks the CD drive and its audio output, and what is its ratio to the master crystal?"
impact: low
impact_note: "long-term drift between CD audio and video"
filed_from: "[CD32 research note](../research/cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4905 — Source of the CD system clock

- **Question** — A CD drive delivers 44 100 audio frames a second from its own clock. It is not established whether the console has a separate crystal for it or derives it from the 28 MHz master clock.
- **Why it matters** — With separate crystals the disc drifts against the picture; with one clock the ratio is fixed and a recording repeats exactly.
- **What the references say** — No documentation read so far names the oscillator (unknown).
- **How it could be settled** — The service manual schematics, or a photograph of the board that shows the crystals near the drive electronics (ticket R-7).
- **Current implementation choice** — None. No drive code exists.
