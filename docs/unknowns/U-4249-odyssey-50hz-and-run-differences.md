---
system: odyssey
component: "board runs and export units"
question: "What was changed in the units adapted to 50 Hz, and what do the run 1, run 2 and BK12 part differences change in behaviour?"
impact: low
impact_note: "region and model options"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4249 — 50hz and run differences

- **Question** — What was changed in the units adapted to 50 Hz, and what do the run 1, run 2 and BK12 part differences change in behaviour? An importer adjusted units to 50 Hz for the United Kingdom, and an export model followed in 1974. The service manual lists the part differences between runs without describing their effect.
- **Why it matters** — A 50 Hz profile needs two periods and possibly other part changes. The run differences move speeds, sizes and levels slightly.
- **What the references say** — Maintained FAQ §3.4 (`single-source`). Service manual run tables on 6500-8 and the BK12 sheets 6500-11 to 6500-13 (`official` for the values). From the parts (`inferred`): run 1 differs from run 2 only in the horizontal sync pulse, about 2.9 µs instead of 3.9 µs. BK12 has smaller spots, a faster ball, an ENGLISH range limited to the picture and a larger ball with a rifle card.
- **How it could be settled** — A schematic or a unit of the export model for 50 Hz. A capture of a BK12 unit for the voltages its sheet does not print, and of a run 1 unit for the pulse.
- **Current implementation choice** — BLAK run 2 is the default. Run 1 and BK12 have tables from `tools/odyssey_derive.py`. The knobs of BK12 span the same places in the picture as those of BLAK. The 50 Hz unit is named in the profile enum and refuses to start.
