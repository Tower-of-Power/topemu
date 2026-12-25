---
system: dc
component: "Maple memory unit"
question: "Do the docked memory unit's Maple replies come from its own firmware, so that a protocol-level model can differ from a real unit in timing or in corner cases?"
impact: medium
impact_note: "every save goes through this device"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5270 — Maple memory unit: who answers when docked

- **Question** — When a memory unit is docked in a controller, are its storage, LCD and timer replies produced by its 8-bit processor running its ROM, or by dedicated logic? Can a program tell a protocol-level model from the real unit (reply latency, busy states during a block write, behaviour while the unit's own program runs)?
- **Why it matters** — The plan (decision D14) ships a protocol-level unit first and the real computer later; both must give the same saves.
- **What the references say** — The function specifications describe the replies, not who produces them. Public hardware write-ups describe the processor, the ROM and the flash.
- **How it could be settled** — Reading the documentation of the unit's ROM entry points; a probe program on a console that times replies during block writes.
- **Current implementation choice** — None yet. The protocol-level part will answer from the function specifications with the reference's latency.
