---
system: arcade
component: "PGM IGS026 sound bridge"
question: "When are Z80 RAM and high latch bytes valid, and can two unread commands generate two NMI edges?"
impact: high
impact_note: "Uploads and back-to-back sound commands can lose bytes or interrupt twice."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5944 — PGM IGS026 sound bridge

**Question** — When are Z80 RAM and high latch bytes valid, and can two unread commands generate two NMI edges?

**Why it matters** — Uploads and back-to-back sound commands can lose bytes or interrupt twice.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
T:330–389 and X:87–96,113–151,197–229 describe bus ownership and read release. D:228–320,334–346 uses byte latches and a pulse.

**How it could be settled** — Phase-sweep BUSRQ during multi-cycle Z80 instructions. Observe BUSAK and the first allowed main access, then write each lane twice before reading the first latch while INT is asserted.

**Current implementation choice** — No PGM implementation yet.
Keep a machine-cycle grant and a held NMI request. Track word storage and the Z80 low byte.
