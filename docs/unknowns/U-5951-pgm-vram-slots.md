---
system: arcade
component: "PGM IGS023 VRAM slots"
question: "What determines a split transfer's second grant and the displayed pixel on forced-priority collisions?"
impact: high
impact_note: "Visible RAM traffic changes CPU progress and fetched tile or palette data."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5951 — PGM IGS023 VRAM slots

**Question** — What determines a split transfer's second grant and the displayed pixel on forced-priority collisions?

**Why it matters** — Visible RAM traffic changes CPU progress and fetched tile or palette data.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`hw-measured` for L observations only, `single-source` for interpretations.
L:197–222,253–271,347–373 records byte pairs and phase clusters. Its slot-boundary explanation is an inference. T:139–150 describes fetch interference without defining the affected pixels.

**How it could be settled** — Capture CPU address and data strobes, memory enables, sync and RGB on the same timeline. Sweep word, byte and read-modify-write cycles across the eight slots with both priority settings.

**Current implementation choice** — No PGM implementation yet.
Retain pending byte phase and follow the final L arbitration hypothesis. Do not insert random delays.
