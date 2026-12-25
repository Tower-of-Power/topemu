---
system: psx
component: "CD-ROM controller responses"
question: "When inside its measured range does a response arrive, and what decides it?"
impact: low
impact_note: "programs that depend on a lucky order of interrupts"
filed_from: "[CD-ROM controller specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4545 — CD-ROM response time spread

- **Question** — When inside its measured range does a response arrive, and what decides it?
- **Why it matters** — The time varies by a factor of ten on a console. A fixed time can hide or cause a race that a program has on some runs only.
- **What the references say** — The community hardware specification gives an average, a minimum and a maximum and explains the spread by housekeeping in the main loop of the sub-CPU (`doc (psx-spx)`). Mednafen adds a random part to a fixed time (`single-source`).
- **How it could be settled** — A disassembly of the sub-CPU firmware, or a long series of measurements that shows the period of the housekeeping.
- **Current implementation choice** — The measured averages, without a random part. The machine is deterministic.
