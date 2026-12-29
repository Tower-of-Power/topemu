---
system: arcade
component: "PGM IGS023 colour and zoom phase"
question: "How do mask polarity, reverse traversal and zoom phase interact at clipped and flipped edges?"
impact: medium
impact_note: "A one-bit phase error moves silhouettes and changes the colour stream consumed by later rows."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5953 — PGM IGS023 colour and zoom phase

**Question** — How do mask polarity, reverse traversal and zoom phase interact at clipped and flipped edges?

**Why it matters** — A one-bit phase error moves silhouettes and changes the colour stream consumed by later rows.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
V:340–393,405–518,710–726 and FS:971–1030 support sparse colours. T:502–544,577–583 differs on polarity, traversal and pattern direction. V treats the last selector specially.

**How it could be settled** — Use asymmetric masks and distinct row colours at heights 31, 32 and 33. Capture A/B addresses and output with both flips, clipping and walking-one patterns including selectors 0 and 15.

**Current implementation choice** — No PGM implementation yet.
Use zero as opaque and V placement and selector rules provisionally. Keep the stream cursor independent of clipping.
