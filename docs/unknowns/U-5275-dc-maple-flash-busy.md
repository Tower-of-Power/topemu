---
system: dc
component: "Maple memory unit"
question: "How soon after a phase acknowledgement can a docked VMU service another request, and what happens to a frame received during flash programming?"
impact: medium
impact_note: "phase retries and durability of saves"
filed_from: "[Maple research](../research/dc/maple.md) (#2908)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5275 — VMU requests during flash programming

- **Question** — Is the next request queued, dropped or answered late while the processor programs and verifies a page? How long is this interval by revision?
- **Why it matters** — An early next phase or final status check can change the result of a save.
- **What the references say** — [R-06, reference 9](../research/dc/maple.md#visual-memory-and-memory-cards) (`single-source`). The US firmware sends an acknowledgement before masking interrupts during programming. The [read capture](../research/dc/maple.md#measurements-from-a-controller-with-vmu-and-jump-pack) does not measure write readiness.
- **How it could be settled** — Use a dedicated test card and a synthetic file. Vary the gap before the next phase or command 13. Record request and response edges, timeouts, final error flags and readback equality for each gap.
- **Current implementation choice** — `top-maple::vmu::Vmu` handles consecutive write phases without an extra flash-programming busy lockout beyond Maple frame transport time, while still deferring commit and error reporting until command `0D` (`GetLastError`).
