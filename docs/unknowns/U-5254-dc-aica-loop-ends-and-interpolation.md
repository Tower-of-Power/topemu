---
system: dc
component: "AICA slots"
question: "Which samples does a slot read at the ends of a loop, and what does it put out between two samples?"
impact: medium
impact_note: "clicks at the seam of looped sounds, the treble of every resampled sound"
filed_from: "[sample playback](../../crates/top-aica/src/play.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5254 — AICA: loop ends and values between samples

- **Question** — After the sample at the loop end, does the slot go on with the loop start or with the sample after it, and does the fraction of the pitch carry over? Does the ADPCM decoder take back its state of the loop start in a normal loop, and keep it in a long stream? What follows the loop end when there is no loop? With how many bits does the slot mix two neighbouring samples? Do octaves 2 to 7 play one octave higher in ADPCM?
- **Why it matters** — Short loops are instrument tones: one sample more or less changes their pitch.
- **What the references say** — The system architecture document lists the samples of an example loop: the end is read, and a sample after the start follows. Its loop start is 3 in the text, but the list goes on with 5, which fits a start of 4. It asks programs to give both ends the same value, so that the rule cannot be heard in a correct sound. For ADPCM it says that values are compared after decoding, and that a long stream needs the last sample of a block repeated at the start of the next (*official*, medium). Its octave table says that the values in brackets, 2 to 7, are one octave higher in ADPCM, and elsewhere that they can make noise. It does not mention mixing; the older chip of the family mixes neighbours in a straight line (*inferred*, medium).
- **R-04** — [Loop seam](../research/dc/aica.md#slot-timing-and-yamaha-adpcm) gives the comparison rule (`single-source (Flycast)`). The end is exclusive and stream ends round up to four samples. Normal loops restore state before decoding the start nibble, streams keep running. Flycast and MAME differ in interpolation precision and WashingtonDC passes the end before wrapping.
- **How it could be settled** — Record loops with distinct endpoint values in every format, a slow ramp and a constant +1 at half phase. Compare ordinary and stream loops with an unaligned end.
- **Current implementation choice** — For a PCM loop with start below end, playback and interpolation wrap to the start in place of the end. The [playback spec](../../crates/top-aica/src/play.rs) records the evidence from stereo streaming buffers. ADPCM and invalid loop ranges retain the inclusive end followed by the sample after the start. The fraction carries over. A normal ADPCM loop takes back the state, a stream keeps it. Without a loop the last value is held until the slot stops. The mix uses 14 bits. ADPCM has no octave of its own.
