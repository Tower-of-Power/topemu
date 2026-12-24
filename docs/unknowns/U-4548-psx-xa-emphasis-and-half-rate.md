---
system: psx
component: "CD-ROM controller, compressed audio"
question: "How does the decoder apply emphasis, and which filter does it use at 18.9 kHz?"
impact: low
impact_note: "the sound of streamed speech at the half rate"
filed_from: "[CD-ROM controller specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4548 — Compressed audio: emphasis and the half rate

- **Question** — How does the decoder apply emphasis, and which filter does it use at 18.9 kHz?
- **Why it matters** — A wrong filter changes the tone of every sound stored at the half rate.
- **What the references say** — `psx-spx` prints the tables for 37.8 kHz and calls them nearly correct, with small rounding errors. For 18.9 kHz it only describes the ringing: lower in pitch and spread over about fifty output samples. It says that the emphasis formula is unknown and that no known game uses it (`doc (psx-spx)`). Mednafen reads the same tables at half the step for 18.9 kHz (`single-source (Mednafen)`). Neither it nor DuckStation applies emphasis (`consensus`).
- **How it could be settled** — A recording of the digital sound output while a console plays a step and a tone at each rate, with and without the emphasis bit.
- **Current implementation choice** — The tables for 37.8 kHz at half the step, and no emphasis.
