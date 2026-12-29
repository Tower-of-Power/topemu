---
system: arcade
component: "PGM IGS003, IGS012 and IGS025"
question: "Which pins are externally strapped or looped back and when does the IGS012 overlay switch become visible?"
impact: medium
impact_note: "Region checks and program-window reads vary by early cartridge revision."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5970 — PGM IGS003, IGS012 and IGS025

**Question** — Which pins are externally strapped or looped back and when does the IGS012 overlay switch become visible?

**Why it matters** — Region checks and program-window reads vary by early cartridge revision.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
O:46–84,129–139 identifies shared strap values. C12:129–157 maps overlay and RAM. J25:5–27 and C22:353–450 indicate board-specific port usage.

**How it could be settled** — Compare documented board revisions and connector continuity. Trace ordinary diagnostic I/O and the first program select after an overlay transition.

**Current implementation choice** — No PGM implementation yet.
Keep strap identity separate from port latches and give each PCB its own decode. Do not infer firmware region from a common DIP.
