---
system: coleco
component: "cartridge header"
question: "What does each pointer and jump slot of the cartridge header after the first two bytes do?"
impact: low
impact_note: "debugger labels and a future open firmware"
filed_from: "[top-coleco](../../crates/top-coleco/src/cart.rs) (issue #2818)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4007 — Cartridge header pointer table

- **Question** — What does each pointer and jump slot of the cartridge header after the first two bytes do?
- **Why it matters** — The firmware interprets the table, so emulation does not depend on it. A header view in the debugger and an own firmware do.
- **What the references say** — The two start patterns are settled. The layout of the remaining header was seen only in second-hand notes (`single-source`).
- **How it could be settled** — Coleco's programmers' manual, or tracing the firmware's reads of `$8002–8023` with a project test cartridge.
- **Current implementation choice** — Only the first two bytes are interpreted.
