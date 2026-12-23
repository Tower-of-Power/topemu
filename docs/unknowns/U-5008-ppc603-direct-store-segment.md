---
system: pippin
component: "PowerPC 603 MMU"
question: "What does the 603 raise for an access to a segment whose T bit is set?"
impact: low
impact_note: "not expected on this machine"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5008 — Direct-store segments on the 603

- **Question** — What does the 603 raise for an access to a segment whose T bit is set?
- **Why it matters** — Not expected on this machine.
- **What the references say** — The 603 does not support direct-store segments. The exact exception and DSISR value were not re-read.
- **How it could be settled** — The 603 manual, memory management chapter.
- **Current implementation choice** — A fetch raises ISI with the no-execute cause; a data access raises DSI with the protection cause.
