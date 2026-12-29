---
system: arcade
component: "PGM IGS027A type 1 mailbox"
question: "Which ARM halfwords share the 68000 aperture, and what drives the changing counter and response clear?"
impact: high
impact_note: "A stride or byte-enable error can make a correct firmware loop wait forever."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5972 — PGM IGS027A type 1 mailbox

**Question** — Which ARM halfwords share the 68000 aperture, and what drives the changing counter and response clear?

**Why it matters** — A stride or byte-enable error can make a correct firmware loop wait forever.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
A1:80–172 maps a narrow shared aperture and read-dependent counter. FA:201–217,362–364,480–484,611–638 models the bridge. Neither establishes every lane or physical clock source.

**How it could be settled** — Compare ordinary transaction widths and spacing on a known type 1 board. Use independent synthetic CPU fixtures to distinguish polling count from elapsed ticks and partial from full acknowledgement.

**Current implementation choice** — No PGM implementation yet.
Start with A1 mailbox half order and masked response effects. Keep counter and addressing isolated from ARM execution.
