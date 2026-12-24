---
system: dc
component: "AICA slots"
question: "What is the exact arithmetic of the amplitude envelope, the filter envelope, the low-pass filter and the ADPCM decoder?"
impact: high
impact_note: "every sound a title plays"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5252 — AICA: envelope, filter and ADPCM arithmetic

- **Question** — The envelope rate tables and step rule, the decay-level comparison, the filter envelope's interpolation between its five levels, the filter's fixed-point form and resonance, the ADPCM step table and clamp rules, the loop behaviour of the long-stream mode, and the low-frequency oscillator waveforms and depths.
- **Why it matters** — The plan (decision D10) makes the chip exact per sample.
- **What the references say** — The system architecture document gives the registers, the envelope times by rate, the oscillator frequencies, and the ADPCM decoder with its formula, factors and limits (*official*, high). It does not say how the decoder rounds, and gives no arithmetic for the envelopes and the filter.
- **How it could be settled** — A research agent describing the reference's arithmetic in our own words (plan ticket R-04); recordings from a console against synthetic samples.
- **Current implementation choice** — The ADPCM decoder follows the document, drops the fraction of each division and limits the value to 16 bits (`crates/top-aica/src/play.rs`). The envelopes (`crates/top-aica/src/envelope.rs`) move at the speed that gives the documented times, spread evenly over the samples; the tables follow a rule of powers of two and quarters, so the chip probably steps in a pattern of samples, and its nominal times would be 7 % longer. The attack takes a sixteenth of the level away in each step, from `3FF`, like the SCSP; that comes within a twentieth of the documented times. With the loop start link the attack waits for the loop start even at full volume. The filter and the oscillator do not exist yet.
