---
system: arcade
component: "PGM IGS027A FIQ and banking"
question: "How long does notification persist while masked and who owns a shared access coincident with bank selection?"
impact: high
impact_note: "A dropped FIQ or a write to the departing bank can deadlock the main CPU."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5973 — PGM IGS027A FIQ and banking

**Question** — How long does notification persist while masked and who owns a shared access coincident with bank selection?

**Why it matters** — A dropped FIQ or a write to the departing bank can deadlock the main CPU.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
A2:49–156 assumes read acknowledgement. A3:60–156 uses a pulse and opposite banks. FA:321,611–638 holds the type 3 request until vector fetch.

**How it could be settled** — Trace notification strobes and SRAM selects during repeated normal handoffs. Compare response latency and first visible bank access against synthetic masked-interrupt experiments.

**Current implementation choice** — No PGM implementation yet.
Use type 2 read acknowledgement and a separate type 3 pending line following FA provisionally. Preserve in-flight ownership.
