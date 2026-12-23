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
- **What the references say** — Maintained FAQ §3.4 (`single-source`). Service manual run tables on 6500-8 (`official` for the values).
- **How it could be settled** — A schematic or a unit of the export model; simulation of each run table.
- **Current implementation choice** — One board profile (BLAK run 2, 60 Hz) is the default; the others are named in the profile enum and refuse to start until their parameters exist.
