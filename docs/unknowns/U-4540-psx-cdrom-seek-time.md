---
system: psx
component: "CD-ROM drive"
question: "How long does a seek take as a function of distance, speed and drive generation?"
impact: medium
impact_note: "loading times and streamed video that seeks"
filed_from: "[CD controller specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4540 — Seek time

- **Question** — How long does a seek take as a function of distance, speed and drive generation?
- **Why it matters** — Programs that stream data place files for the real seek time. Loading times follow from it.
- **What the references say** — `psx-spx` ("CDROM Drive", response timings) says that seek timings are still unknown and probably complicated (`doc (psx-spx)`). Mednafen adds a part for the distance, a second for a stopped motor, a longer settling time for far seeks and for a paused drive, and a random part of up to 25,000 system clocks (`single-source (Mednafen)`).
- **How it could be settled** — Measure the second response of the seek commands over a grid of distances, at both speeds, on several models.
- **Current implementation choice** — The times of Mednafen without the random part (note 20 of the specification).
