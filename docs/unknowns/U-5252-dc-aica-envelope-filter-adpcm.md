---
system: dc
component: "AICA slots"
question: "Which envelope steps, filter coefficients and ADPCM saturation points can be confirmed on the console?"
impact: high
impact_note: "every sound a title plays"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5252 — AICA: envelope, filter and ADPCM arithmetic

- **Question** — What are the initial attenuation, rate scaling at negative octaves, attack shape, filter sweep time, feedback precision and order of ADPCM saturation? Loop state is tracked in U-5254 and modulation in U-5257.
- **Why it matters** — The plan (decision D10) makes the chip exact per sample.
- **What the references say** — [R-04](../research/dc/aica.md#slot-timing-and-yamaha-adpcm) gives the decoder, [envelopes](../research/dc/aica.md#envelopes) and [filter response](../research/dc/aica.md#filter). Sega's nominal filter times (`official`) are about half Flycast's. The comparison uses Flycast's exponential attack and two-pole filter (`single-source`). Flycast and MAME both truncate a positive ADPCM magnitude and cap it before applying the sign, then saturate the predictor. WashingtonDC lacks these limits.
- **How it could be settled** — Record the slot monitor over a constant tone with and without loop link, sweep negative octaves, then record isolated impulses at fixed cutoff and several resonances. Decode a run of large positive nibbles followed by a large negative one to expose the intermediate cap.
- **Current implementation choice** — [Playback](../../crates/top-aica/src/play.rs) limits only the final predictor. [Envelopes](../../crates/top-aica/src/envelope.rs) start amplitude at `3FF`, remove a sixteenth plus one per attack step and move cutoff at Sega's nominal speeds. [Filter](../../crates/top-aica/src/filter.rs) and [mixer](../../crates/top-aica/src/mixer.rs) scale each slot sample to 20 bits, apply Flycast's two-pole low-pass difference equation, skip both filtering and cutoff motion on bypass (register `28` bit 5 or `Q = 4` with `FLV0..=4 >= 1FF8`, keeping filter history retained until key-on or voice end), and honour register `28` bit 6 attenuation bypass; hardware pole locations, rounding and saturation remain open here.
