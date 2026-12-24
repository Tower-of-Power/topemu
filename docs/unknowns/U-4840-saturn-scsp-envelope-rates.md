---
system: saturn
component: "SCSP envelope"
question: "How fast does the SCSP envelope change for each rate value, and how does key rate scaling alter the rate?"
impact: high
impact_note: "attack and decay of every sound"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4840 — SCSP envelope rate tables and key rate scaling

- **Question** — For each 6-bit effective rate, at which samples does the 10-bit attenuation change and by how much, in attack and in decay? How are KRS, OCT and FNS combined into the effective rate?
- **Why it matters** — Every instrument is shaped by the envelope. A wrong table changes the length of notes.
- **What the references say** — The SCSP manual (ST-077-R2) describes the register fields and their direction, minimum and maximum. A step table has not been found in it (unknown). The reference emulator (reference 3 of the crate header) derives the steps from the sample counter (reading).
- **How it could be settled** — A recording of the digital output of a console for each rate.
- **Current implementation choice** — The reading of the reference emulator: rates from 18h up step every second sample, each two rates less take twice as long, and an odd rate gives three steps in the time of two; the size of a step grows only from 18h up. KRS plus OCT, limited to 0..15, is added to the rate and KRS = 15 turns the scaling off; FNS plays no part. Values from the document are fields only.
