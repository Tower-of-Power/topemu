---
system: dc
component: "AICA DSP"
question: "When are DSP memory and effect writes visible, and which state crosses a sample boundary?"
impact: high
impact_note: "delay timing and repeated writes in reverb and echo programs"
filed_from: "[DSP](../../crates/top-aica/src/dsp.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5258 — AICA: encoding and order of a DSP step

- **Question** — Does a simultaneous input read see arriving memory data? Can the last read in a frame reach the next frame? Which latches persist, and do repeated effect writes replace or add?
- **Why it matters** — A delay program can read the previous sample if a write arrives one step late. Adding repeated writes instead of replacing them changes the effect level and can overload the mix.
- **What the references say** — [R-04 DSP comparison](../research/dc/aica.md#dsp-steps) confirms the step table against Flycast, including the six-bit address selector, and describes the packed format. Flycast reads the old input, captures a read two steps later within a frame and replaces the output (`single-source`). MAME forwards arriving data and adds outputs. Only MAME's interpreter honours the linear selector of Sega §8.1.1.8 (`official`).
- **How it could be settled** — Issue a read at step 1 and capture at step 3 while reading the destination. Repeat across steps 127 and 1. Send two distinct positive constants to one effect and observe the last value versus the sum.
- **Current implementation choice** — [DSP](../../crates/top-aica/src/dsp.rs) uses six address bits, both memory formats, a two-step delay across frames, write-before-read for memory inputs and replacement for effect outputs. Arithmetic latches survive the frame boundary.
