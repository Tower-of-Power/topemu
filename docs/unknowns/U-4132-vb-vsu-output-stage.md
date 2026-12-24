---
system: vb
component: "VSU"
question: "What gain and speaker response does the analogue output stage apply?"
impact: low
impact_note: "tone colour"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4132 — VSU analogue output stage

**Question** — The documentation gives the mixing to 10 bits per side and the output capacitor: 100 ohm and 220 microfarad, a high-pass filter at about 7.2 Hz. The gain of the amplifier and the response of the built-in speakers are not covered.

**Why it matters** — Loudness and tone colour through the speakers and the headphone jack.

**What the references say** — Sacred Tech Scroll, section "Analog Output" (doc-verified for the filter).

**How it could be settled** — Schematic reading and a console recording of a step signal.

**Current implementation choice** — `top-vsu` delivers the converter input. The filter belongs to the machine's sound path and is not written yet.
