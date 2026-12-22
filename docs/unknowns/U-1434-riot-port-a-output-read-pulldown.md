---
system: a2600
component: "RIOT port A"
question: "Does an output-configured port A bit with latch 1 read back 0 when the peripheral holds the pin low (wired-AND), or always read the latch?"
impact: medium
impact_note: "keypad/SaveKey-class peripherals that contest output lines"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1434 — Port A output-bit readback against a peripheral holding the pin low

Reference numbers below refer to the numbered list in `crates/top-riot/src/lib.rs`.

- **Question** — The logic rule is settled (port A reads the actual pad even in output mode [1]): can an attached device pull a driven-high port A pad below the RIOT's input threshold, so that a read returns 0 against a latch of 1? How strong is the RIOT driver relative to typical peripherals and the board pull-ups?
- **Why it matters** — Output-configured port A bits are used both to drive peripherals (keypads, SaveKey/AtariVox-style devices, booster grips) and, in the wired-AND reading, as a way for the peripheral to signal back. The two readings disagree exactly when the peripheral contests the line, which is the interesting case for such devices.
- **What the references say** — The datasheet states that port A data "is read directly from the PA pins" during any read, and that an output pin's readback equals its output register only if the pin voltage reaches a logic-one level; port B by contrast reads its output register for output bits (official [1] p. 7). Stella returns the presented level ANDed with the pin level, so a held-low output bit reads 0 (single-source (Stella) [2]), and Gopher2600 derives the same wired-AND table for SWCHA (single-source (Gopher2600) [3]). MAME's generic device model returns the latch for output bits regardless of the pin (single-source (MAME) [4]). None of the references models the electrical contest itself; what remains unknown is only whether a real peripheral can pull the pad across threshold against the driver.
- **How it could be settled** — A test ROM (or a small CPU-less rig) configuring SWACNT bit = 1, SWCHA bit = 1, with the connector pin pulled to ground through a resistor swept over peripheral-like values, reading SWCHA back; repeat at latch 0 and measure the pin voltage to get the driver strength.
- **Current implementation choice** — The wired-AND rule (output bit reads 0 while its switch/device holds the pin low), following the datasheet pad rule and Stella as the divergence contract (behaviour 3, `crates/top-riot/src/lib.rs`).
