---
system: sg1000 / sc3000
component: "SG palette levels"
question: "What are the measured palette levels at each stock Sega video output?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0527 · What are the measured palette levels at each stock Sega video output?

**Why it matters.** Golden display captures depend on encoder, loading and black/white calibration.

**Evidence.** [TI](https://peacockmedia.software/tms/TMS9918datasheet.pdf) table 2-3 supplies nominal chip signals (`official`). [Drushel’s R80 ADAM](https://www.colecoadam.net/newsletters/This%20Week%20with%20My%20Coleco%20ADAM%20-%20Collection%20by%20Rich%20Drushel%20%28incomplete%29.pdf#page=162) supplies a named 9928A framegrab (`hw-measured` on ADAM). Neither establishes final RGB triplets for the SG composite/RF or SC PAL chain.

**How to settle it.** Display 15 solid swatches and a transparent/backdrop case, capture composite or component before the encoder and the stock connector, documenting levels, decoder, board and termination.

**Current choice.** Use TI colour indices for pixel tests and nominal signals for rendering. Absolute output levels on SG/SC remain unknown. Stage 1 only. No implementation or hack introduced.
