---
system: arcade
component: "PGM IGS023 object refresh"
question: "Is DMA edge triggered or sampled at a fixed dot, and what object work fits in one line?"
impact: high
impact_note: "A late list change, busy CPU or dense overlap can affect a whole frame."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5952 — PGM IGS023 object refresh

**Question** — Is DMA edge triggered or sampled at a fixed dot, and what object work fits in one line?

**Why it matters** — A late list change, busy CPU or dense overlap can affect a whole frame.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
V:650–689,812–829,881–911 samples an enable and stops on a low-15-bit zero or slot 255. T:170,466–496 describes a pulse. FS:525–580 models transfers without proving the silicon line budget.

**How it could be settled** — Toggle D0 on either side of line 220 dot 511, then hold for two frames. Count main reads and release clocks. Increase overlapping widths and heights independently while monitoring B fetches and output.

**Current implementation choice** — No PGM implementation yet.
Use the timed enable and 256-slot ceiling. Do not impose an invented per-line count or extend width with W4 D15.
