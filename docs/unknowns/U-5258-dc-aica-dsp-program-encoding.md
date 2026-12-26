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

- **Question** — Does a simultaneous input read see arriving memory data? Can the last read in a frame reach the next frame? Which latches persist, and do repeated effect writes replace or add?
- **Why it matters** — Games load ready programs for reverb, echo and other effects. They are only bits: one field in the wrong place makes noise or silence.
- **What the references say** — [R-04 DSP comparison](../research/dc/aica.md#dsp-steps) confirms the step table against Flycast, including the six-bit address selector, and describes the packed format. Flycast reads the old input, captures a read two steps later within a frame and replaces the output (`single-source`). MAME forwards arriving data and adds outputs. Only MAME's interpreter honours the linear selector of Sega §8.1.1.8 (`official`).
- **How it could be settled** — Issue a read at step 1 and capture at step 3 while reading the destination. Repeat across steps 127 and 1. Send two distinct positive constants to one effect and observe the last value versus the sum.
- **Current implementation choice** — [DSP](../../crates/top-aica/src/dsp.rs) uses six address bits, both memory formats, a two-step delay across frames, write-before-read for memory inputs and replacement for effect outputs. Arithmetic latches survive the frame boundary.
