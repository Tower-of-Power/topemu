---
system: intv
component: "STIC registers and bus"
question: "What do STIC registers return in their unimplemented bits and in bits 15:14, what does an access outside the access windows do, and what does an unmapped address read?"
impact: medium
impact_note: "programs that read back registers; open-bus reads"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4302 — STIC registers and bus: stic readback and floating bus

- **Question** — What do STIC registers return in their unimplemented bits and in bits 15:14, what does an access outside the access windows do, and what does an unmapped address read?
- **Why it matters** — Programs that read back registers; open-bus reads.
- **What the references say** — The write-ups agree that unimplemented bits read as one inside the chip's 14-bit data path and that unmapped addresses read `$FFFF` (Intellivision Wiki, single-source for the masks). They do not state bits 15:14 for every register, nor the value seen when the registers are read during active display.
- **How it could be settled** — Read every register address and its aliases in both windows and during active display on a console, after writing all-zeros and all-ones.
- **Current implementation choice** — Unimplemented bits read as one, bits 15:14 read as zero for registers narrower than 14 bits, a write outside the window is ignored and a read outside it returns `$3FFF`, unmapped reads return `$FFFF`.
