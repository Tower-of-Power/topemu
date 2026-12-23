---
system: pippin
component: "Pippin models"
question: "How much RAM is on the board of the @WORLD and the KMP 2000, and how does the ROM size memory?"
impact: medium
impact_note: "machine models and the memory option"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5022 — RAM per model

- **Question** — How much RAM is on the board of the @WORLD and the KMP 2000, and how does the ROM size memory?
- **Why it matters** — Machine models and the memory option.
- **What the references say** — The encyclopedia article gives 6 MB for the Atmark and, in one place, 8 MB for the @WORLD. No figure for the KMP 2000.
- **How it could be settled** — Research ticket R-DOCS; board photographs with memory part numbers.
- **Current implementation choice** — `Model::onboard_ram` returns 6 MiB for the Atmark and `None` for the others.
