---
system: dc
component: "AICA mixer"
question: "How does the mixer combine the volumes of a slot, where does it round, and where does it limit the sum?"
impact: low
impact_note: "the last bits of every sound, and the shape of an overdriven output"
filed_from: "[mixer](../../crates/top-aica/src/mixer.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5256 — AICA: precision and limits of the mixer

- **Question** — Are the envelope, the total level, the send level and the pan added as decibels before one multiplication, or are there several multiplications with their own rounding? Is the curve between two steps of 6 dB exact or a straight line? How many bits does the sum of the 64 slots have, and is it limited before or after the master volume?
- **Why it matters** — The plan (decision D10) makes the chip exact per sample.
- **What the references say** — The system architecture document gives the volumes in decibels by register value (*official*, high) and says that the DSP inputs have no protection against overflow. It gives no arithmetic. The older chip of the family is described with straight lines between the steps of 6 dB, which would miss the documented 3 dB of a total level bit by half a decibel.
- **R-04** — [Mixer comparison](../research/dc/aica.md#mixer-and-effects) gives Flycast's single gain per slot route and separate level and pan products on returns (`single-source`). The reference reduces 18-bit output by two bits for a 16-bit sink. Its mono average differs from Sega's description.
- **How it could be settled** — Record digital output for a constant sample at consecutive gains, hard pan in mono and enough in-phase slots to overload the sum before master attenuation.
- **Current implementation choice** — One attenuation in steps of 6/64 dB, one multiplication with an exact 16-bit table, the fraction dropped for each slot and side. The sum has 32 bits and is limited to 16 bits after the master volume.
