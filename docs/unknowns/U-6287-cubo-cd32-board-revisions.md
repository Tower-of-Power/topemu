---
system: arcade
component: "Cubo CD32 board revisions and title attribution"
question: "How many Cubo CD32 hardware revisions exist, and which titles belong to each (including whether Croupier is Cubo CD32)?"
impact: medium
impact_note: "sets revision profiles and Arcade catalogue membership"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6287 — Cubo CD32 board revisions and title attribution

## Question

How many distinct Cubo CD32 hardware revisions were shipped by C.D. Express
(base JAMMA adapter, expansion board with DIPs/NVRAM/RTC/PIC, touchscreen,
hopper/payout), and which software titles map to each revision? In particular,
does *Croupier* run on Cubo CD32 hardware or on a different Italian arcade
platform?

## Why it matters

`top-arcade` models each hardware configuration explicitly in the recipe (never
via per-title runtime hacks). Misattributing a non-Cubo title (or omitting a
revision's peripheral) breaks both the catalogue and hardware fidelity.

## What the references say

- **C1, C2, C3** (`consensus`): Confirm the core C.D. Express Cubo CD32
  lineup (*Candy Puzzle*, *Harem Challenge*, *Laser Quiz*, *Magic Number*,
  *Magic Premium*, *Odeon Twister* 1/2, etc.).
- **C11** (`single-source`): Public `cubo.cpp` index listings reviewed here
  list `cndypuzl`, `haremchl`, `lsrquiz`, `lsrquiz2`, `lasstixx`, `mgnumber`,
  `mgprem11`, `eldorado`, `odeontw2` — **not** *Croupier*. Separate search
  hits associate *Croupier* with unrelated roulette/casino Italian arcade
  hardware (e.g. Playmark), leaving its Cubo CD32 attribution unverified.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Audit the full set list in pinned MAME `src/mame/amiga/cubo.cpp`, Amiga
Hardware Database, and surviving C.D. Express flyers/manuals, and verify
*Croupier*'s actual PCB/driver family before adding any catalogue row.

## Current implementation choice

No driver yet. *Croupier* is marked `unknown` in the research table and is
excluded from implementation milestones until confirmed.
