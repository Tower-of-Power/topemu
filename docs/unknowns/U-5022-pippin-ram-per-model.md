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
- **What the references say** — The encyclopedia article gives 6 MB for the Atmark and, in one place, 8 MB for the @WORLD; community wiki and hardware listings instead report 6 MB for both Bandai models (Atmark PA-82001 and @WORLD) and 8 MB for the Katz Media KMP 2000 (read 2026-12-25; no board photo of the @WORLD or KMP 2000 memory chips was inspected). DingusPPC `82aa59be` has banks of 4 MB and 1 MB on the board and copies only the pages that the ROM probes, at `0x400000`, `0xC00000` and `0xC01000` of each window (`devices/memctrl/aspen.cpp:112-170`). MAME `43299ee9` repeats the same pages, to the same places, for banks of 1, 4 and 8 MB (`src/mame/apple/pippin.cpp:99-140`). For a bank of 16 MB, DingusPPC still replaces the page at `0xC01000`, which is inside the bank; that looks like an accident of its formula. Apple's technical notes, as reproduced on the Higher Intellect wiki, give "6MB combined system and video memory" and expansion cards of 2, 4 and 8 MB. With 1 MB of video memory that is the 5 MB of the emulators. A museum copy of the vendor's questions and answers calls the Japanese and the American console functionally the same, which speaks for the same figure on the @WORLD and against the 8 MB. ClassicMac `980eb68d` (derived from DingusPPC, see section 5 of the [research note](../research/pippin/README.md)) has the same banks and the same repeated pages; its manual says 5 MB on the board, without a source. A card of 2 MB is not a bank size of either emulator, so it would have to be two banks of 1 MB; that is a deduction.
- **How it could be settled** — Research ticket R-DOCS; board photographs with memory part numbers.
- **Current implementation choice** — `Model::onboard_banks` returns 4 MiB and 1 MiB for all three models on the shared reference board, and `Model::default_expansion_mib` fits a stock 2 MiB expansion module (`[4, 1, 1, 1]` MiB = 7 MiB system RAM + 1 MiB frame buffer = 8 MiB combined) on `Kmp2000` while leaving `Atmark` and `@WORLD` at 0 MiB (5 MiB system RAM + 1 MiB frame buffer = 6 MiB combined). `map::bank_alias` holds the pages that repeat, as in both emulators and with the 16 MB page of DingusPPC. The rest of a window does not answer.
