---
system: psx
component: "CD-ROM controller result queue"
question: "What does a read of the result queue return when it is empty or read past its contents, and what does an interrupt acknowledge do to the queue and to a command that is waiting?"
impact: medium
impact_note: "programs that read a fixed number of response bytes, or acknowledge before reading"
filed_from: "[CD-ROM controller interface specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4543 — CD-ROM result queue edge cases

- **Question** — What does a read of the result queue return when it is empty or read past its contents, and what does an interrupt acknowledge do to the queue and to a command that is waiting?
- **Why it matters** — Some programs read more bytes than a response holds, and some acknowledge the interrupt before they read the response. A wrong rule gives them stale or missing bytes.
- **What the references say** — The community hardware specification describes the queue and its flag in the status byte. Its statements on reads past the end and on the effect of an acknowledge were not read line by line for this crate (`doc (psx-spx)`).
- **How it could be settled** — Read the remaining sections of the specification in full, then confirm with the published controller test programs.
- **Current implementation choice** — A read of an empty queue returns zero. An acknowledge clears flags only and leaves the queue as it is.
