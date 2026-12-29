---
system: arcade
component: "TourVisión HuC6280 CPU/PSG revision"
question: "Which revisions fit HuC6280 versus HuC6280A across V1, V4, and V4 integrated PCBs?"
impact: low
impact_note: "PSG waveform normalization and revision identity"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6264 — HuC6280 vs HuC6280A silicon revision

## Question

Which TourVisión revisions ship with `HuC6280` versus `HuC6280A` (and `HuC6260` vs `HuC6260A`)?

## Why it matters

TopEmu's `top-audio::pce::PceMixer` applies different PSG normalization divisors for `HuC6280` (`raw × 32767 / 47430`) versus `HuC6280A` (`raw × 32768 / 24480`).

## What the references say

MAME's V4 integrated PCB diagram in `src/mame/pce/tourvis.cpp:89–90` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) labels `HuC6280A` and `HuC6260A` (`single-source (MAME)`). V1 and standard V4 reuse stripped retail PC Engine PCBs (System11 `?p=1785`), which may carry either `HuC6280` or `HuC6280A` depending on donor console date.

## How it could be settled

Survey chip markings across multiple V1, standard V4 sub-board, and V4 integrated motherboards.

## Current implementation choice

No driver yet. Plan exposes CPU/PSG revision in `top-arcade-tourvision` config and defaults V4 integrated to `HuC6280A`.
