---
system: marty
component: "System"
question: "What do the console-only ports 0487h, 0488h, 0494h and 0496h control?"
impact: low
impact_note: "an unnoticed bank or memory card function"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4713 — Console-only latches at 0487h to 0496h

**Question** — What do the console-only ports 0487h, 0488h, 0494h and 0496h control?

**Why it matters** — An unnoticed bank or memory card function.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) stores them as latches with no effect and says the system ROM writes them at reset. The neighbour `0486h` write-protects the backup RAM in the same source. No document mentions them. They sit next to the IC card ports.

**How it could be settled** — Trace the system ROM's writes and probe the ports with a card inserted.

**Current implementation choice** — Readable latches with no effect.
