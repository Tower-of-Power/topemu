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
- **What the references say** — The SCSP manual (ST-077-R2) describes the register fields and their direction, minimum and maximum. A step table has not been found in it (unknown).
- **How it could be settled** — The reference emulator first (plan ticket R-08); then a recording of the digital output of a console for each rate.
- **Current implementation choice** — None. The envelope is not modelled yet (plan ticket SCSP-03).
