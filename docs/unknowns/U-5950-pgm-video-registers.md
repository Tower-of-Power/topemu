---
system: arcade
component: "PGM IGS023 register sampling"
question: "When are scroll, scale and control sampled, and which buffer and zoom registers read back?"
impact: medium
impact_note: "Raster splits, diagnostic reads and non-unit background scale can disagree despite matching static scenes."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5950 — PGM IGS023 register sampling

**Question** — When are scroll, scale and control sampled, and which buffer and zoom registers read back?

**Why it matters** — Raster splits, diagnostic reads and non-unit background scale can disagree despite matching static scenes.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
T:131–190,438 describes write-only zoom and scale fields. V:53–70,145–158,232–256,789–794,834–856 exposes buffer writes and unity rendering. FV:345–378 gives another decode model.

**How it could be settled** — Sweep a single register write over a line of numbered synthetic tiles. Read each lane before and after DMA and vary scale by one around unity.

**Current implementation choice** — No PGM implementation yet.
Use the smaller mirrored BG page and V register map. Test scale outside unity separately before claiming its accuracy.
