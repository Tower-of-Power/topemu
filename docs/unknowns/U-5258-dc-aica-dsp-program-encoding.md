---
system: dc
component: "AICA DSP"
question: "Where are the fields of a DSP step, how is a packed sample stored, and in which order does a step do its work?"
impact: high
impact_note: "every reverb and echo; a wrong place of one field breaks all programs"
filed_from: "[DSP](../../crates/top-aica/src/dsp.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5258 — AICA: encoding and order of a DSP step

- **Question** — At which bits of the four program words are the fields of a step? Which form does a sample have in the ring buffer without the linear bit? How many steps after a request can a step store the memory value? Does a step read the work buffer before it writes to it, and does a latch count from the same step or from the next one? Does an output write replace the output or add to it?
- **Why it matters** — Games load ready programs for reverb, echo and other effects. They are only bits: one field in the wrong place makes noise or silence.
- **What the references say** — The system architecture document (§8.1.1.8) names every field, its width and its meaning (*official*, high), but not its place. The widths add up to 55 bits. It allows a memory request in odd steps only, and says that the latch for Y counts from the next step on. It does not say when memory data arrives, and does not describe the packed form.
- **How it could be settled** — Test programs on a console that read the work registers back, or a program from a sound driver whose effect is known.
- **Current implementation choice** — The places are from memory of public descriptions of the chip and fill the 55 bits exactly (confidence medium). The packed form is the one of the SCSP, the older chip of the family: sign, four bits of exponent, eleven of fraction. A step reads before it writes, latches count from the next step, a memory value arrives two steps after its request (from memory, medium), and an output write replaces the output.
