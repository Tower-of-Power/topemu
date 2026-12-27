---
system: dc
component: "Maple memory unit"
question: "Do the docked memory unit's Maple replies come from its own firmware, so that a protocol-level model can differ from a real unit in timing or in corner cases?"
impact: resolved
impact_note: "every save goes through this device"
filed_from: "[Maple research](../research/dc/maple.md) (#2908)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5270 — Maple memory unit: who answers when docked

- **Question** — When a memory unit is docked in a controller, are its storage, LCD and timer replies produced by its 8-bit processor running its ROM, or by dedicated logic? Can a program tell a protocol-level model from the real unit (reply latency, busy states during a block write, behaviour while the unit's own program runs)?
- **Why it matters** — The plan (decision D14) ships a protocol-level unit first and the real computer later; both must give the same saves.
- **Resolved for the US v1.05 unit** — The serial hardware receives into work RAM. The docked firmware services the interrupt, interprets the request and constructs the reply. It acknowledges a write phase before programming and checking flash. A model that completes the write at acknowledgement can therefore give a different result. See [R-06, references 6 and 9](../research/dc/maple.md#visual-memory-and-memory-cards) (`single-source` firmware analysis, `hw-measured` gaps during reads).
- **Console check** — Compare the reply to an out-of-order phase with the later command 13 result. The duration of the write busy interval and handling of overlapping requests remain [U-5275](U-5275-dc-maple-flash-busy.md).
- **Current implementation choice** — `top-maple::vmu::Vmu` implements the protocol-level unit (D14 step 1): each `FT1` `BlockWrite` phase acknowledges before error reporting and stages 128 bytes, committing the full 512-byte block to flash only when `GetLastError` (`0D`) succeeds with zero accumulated errors.
