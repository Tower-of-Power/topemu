---
system: psx
component: "CD-ROM controller result queue"
question: "What does the result queue return after an interrupt acknowledge drained it, and what happens to a further parameter write when the parameter queue is full?"
impact: medium
impact_note: "programs that acknowledge before reading the response"
filed_from: "[CD-ROM controller interface specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4543 — CD-ROM result queue edge cases

- **Question** — What does the result queue return after an interrupt acknowledge drained it, and what happens to a further parameter write when the parameter queue is full?
- **Why it matters** — Some programs read more bytes than a response holds, and some acknowledge the interrupt before they read the response. A wrong rule gives them stale or missing bytes.
- **What the references say** — The community hardware specification describes reads past the response: zero bytes up to the sixteenth, then the same bytes again. It says that an acknowledge drains the queue, without saying whether the stored bytes and the read position change (`doc (psx-spx)`).
- **How it could be settled** — A hardware test that acknowledges with response bytes left and then reads sixteen bytes; and one that writes seventeen parameter bytes.
- **Current implementation choice** — An acknowledge clears the available flag and keeps the stored bytes and the read position. A write to a full parameter queue is dropped.
