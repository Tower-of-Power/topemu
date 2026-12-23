---
system: vb
component: "VSU"
question: "What filter and level does the analogue output stage apply?"
impact: low
impact_note: "tone colour"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4132 — VSU analogue output stage

**Question** — The mixing to 10 bits per side is documented; the amplifier and filter after the chip are not.

**Why it matters** — Tone colour through the speakers and the headphone jack.

**What the references say** — Not covered in the documentation read.

**How it could be settled** — Schematic reading and a console recording of a step signal.

**Current implementation choice** — No filter beyond the project resampler.
