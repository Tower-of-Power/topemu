---
system: pippin
component: "Pippin models"
question: "How much RAM is on the board of the @WORLD and the KMP 2000, and how does a RAM bank repeat inside its 16 MB window?"
impact: medium
impact_note: "machine models and the memory option"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5022 — RAM per model

- **Question** — How much RAM is on the board of the @WORLD and the KMP 2000, and how does a RAM bank repeat inside its 16 MB window?
- **Why it matters** — Machine models and the memory option; the ROM sizes memory by the aliases.
- **What the references say** — The encyclopedia article gives 6 MB for the Atmark and, in one place, 8 MB for the @WORLD. No figure for the KMP 2000. DingusPPC `82aa59be` has banks of 4 MB and 1 MB on the board and copies only the pages that the ROM probes, at `0x400000`, `0xC00000` and `0xC01000` of each window (`devices/memctrl/aspen.cpp:112-170`). MAME `43299ee9` repeats the same pages, to the same places, for banks of 1, 4 and 8 MB (`src/mame/apple/pippin.cpp:99-140`). For a bank of 16 MB, DingusPPC still replaces the page at `0xC01000`, which is inside the bank; that looks like an accident of its formula.
- **How it could be settled** — Research ticket R-DOCS; board photographs with memory part numbers.
- **Current implementation choice** — `Model::onboard_banks` returns 4 MiB and 1 MiB for the Atmark and `None` for the others. `map::bank_alias` holds the pages that repeat, as in both emulators and with the 16 MB page of DingusPPC. The rest of a window does not answer.
