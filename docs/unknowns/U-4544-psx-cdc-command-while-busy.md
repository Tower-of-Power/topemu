---
system: psx
component: "CD-ROM controller command intake"
question: "What happens when a command is written while the busy bit is still set?"
impact: medium
impact_note: "programs that send commands back to back without waiting"
filed_from: "[CD-ROM controller interface specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4544 — CD-ROM command written while busy

- **Question** — What happens when a command is written while the busy bit is still set?
- **Why it matters** — A program that does not wait for the busy bit depends on which of the two commands runs and on which responses arrive.
- **What the references say** — The community hardware specification says an early command can overwrite the earlier one or take precedence over it, and calls the result unpredictable (`doc (psx-spx)`).
- **How it could be settled** — A hardware test that sends pairs of commands with a controlled delay and records every response.
- **Current implementation choice** — A command waits while a response is pending. A later command replaces the waiting one; the parameter queue is shared.
