---
system: marty
component: "Floppy"
question: "Does bit 2 of port 0208h select side 0 or side 1 when it is 1?"
impact: medium
impact_note: "every double-sided disk reads the wrong side"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4703 — Polarity of the floppy side bit

**Question** — Does bit 2 of port 0208h select side 0 or side 1 when it is 1?

**Why it matters** — Every double-sided disk reads the wrong side.

**What the references say** — The text of the *FM TOWNS Technical Databook* (3rd ed.), page 257, gives 0 for side 1 and 1 for side 0. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`), `src/drive/fdc_inline.h:79`, uses 1 for side 1. Tsugaru (`ref: TOWNSEMU@778cfd689891dbc055a0403b5ea31cc10bae3410:src/towns/fdc/fdc.cpp:595`) does the same and notes the doubt.

**How it could be settled** — Boot any double-sided system disk: only one polarity works.

**Current implementation choice** — 1 selects side 1.
