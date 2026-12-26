---
system: dc
component: "AICA slots"
question: "What generates the noise of a slot and of the oscillator, and when does the low-frequency oscillator restart?"
impact: low
impact_note: "wind, hits and vibrato in titles that use the chip's own noise or oscillator"
filed_from: "[low-frequency oscillator](../../crates/top-aica/src/lfo.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5257 — AICA: noise source and phase of the oscillator

- **Question** — Which generator makes the noise that a slot can play instead of a sample, is it shared by all slots, and does the noise wave of the oscillator come from it? Does the oscillator start again at key on, or only while its reset bit is set? In which half does each wave start? Is the bend of the pitch added to the frequency number or multiplied with the pitch?
- **Why it matters** — The plan (decision D10) makes the chip exact per sample. Until the generator is known, noise stays silent.
- **What the references say** — The system architecture document names the noise setting for a slot and for both waves, gives all frequencies and depths of the oscillator, and says that the reset bit has no effect on noise (*official*, high). It does not describe the generator and does not mention key on.
- **R-04** — [Oscillator comparison](../research/dc/aica.md#low-frequency-oscillator) specifies the divider and wave shapes. Flycast preserves phase at key on and bends pitch exponentially in cents (`single-source`). MAME starts the pitch waves at different phases. Neither establishes the hardware noise sequence.
- **How it could be settled** — Capture simultaneous noise slots and compare their correlation. Restart a constant slot mid-wave, then separately pulse and hold oscillator reset. Measure pitch at both extremes of each wave.
- **Current implementation choice** — The noise setting of a slot is not looked at, and the noise wave has no effect. The oscillator starts again at key on. The bend multiplies the pitch, which gives the documented cents for every frequency number.
