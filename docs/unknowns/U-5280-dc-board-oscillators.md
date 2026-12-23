---
system: dc
component: "Board clocks"
question: "Which oscillators does the board carry, what are their exact frequencies, and are the processor, video and audio clocks derived from a common source?"
impact: medium
impact_note: "the rationals between the three time domains"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5280 — Board clocks: oscillators and their relation

- **Question** — The exact input frequency behind the nominal 200 MHz processor clock, and whether the 27 MHz video clock and the 33.8688 MHz audio clock are independent crystals or divided from one source.
- **Why it matters** — The plan (decision D5) uses three independent domains related by exact rationals; frame-to-sample and frame-to-instruction ratios follow from these numbers.
- **What the references say** — Secondary sources give 200 MHz for the processor (often as 33.3333 MHz multiplied by 6), 27 MHz for video and 33.8688 MHz for audio. No manufacturer document read states the crystals.
- **How it could be settled** — The service manual's schematic or a board photograph with legible oscillator markings; a long-run drift measurement between audio samples and video frames on a console.
- **Current implementation choice** — `top-dc` declares the nominal values as constants and treats the three clocks as independent.
