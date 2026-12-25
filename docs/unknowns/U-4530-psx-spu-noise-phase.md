---
system: psx
component: "sound"
question: "At which samples of its period does the noise generator of the sound chip shift, and when does its timer restart?"
impact: low
impact_note: "the exact waveform of noise effects; the pitch does not change"
filed_from: "[sound specification](../../crates/top-psx-spu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4530 — Phase of the noise generator

- **Question** — At which samples of its period does the noise generator of the sound chip shift, and when does its timer restart?
- **Why it matters** — The number of shifts per second is agreed on, but the places inside a period decide the exact waveform.
- **What the references say** — The community hardware specification gives a timer that counts down by the step and reloads by the shift, once or twice when it passes zero (`doc (psx-spx)`). One reference emulator uses a free-running count with fixed places, and says it follows hardware measurements (`single-source (DuckStation)`). Another adds the step to a three-bit counter at each timer overflow (`single-source (Mednafen)`). The three put the additional shifts of steps 1 to 3 at different samples.
- **How it could be settled** — A hardware test that records a noise voice through the capture buffer for each step, and that changes the shift in the middle of a period.
- **Current implementation choice** — A free-running sample count. A period of `0x20000 >> shift` samples has eight parts; a shift falls at the start of parts 0, 2, 4 and 6, and also of part 1 from step 1, part 5 from step 2 and part 3 for step 3.
