---
system: jag
component: "CD BIOS calling convention"
question: "Do CD BIOS calls preserve every register outside their documented list, and do the calls without a wait flag wait for the drive?"
impact: low
impact_note: "only a high-level replacement would depend on it"
filed_from: "[CD BIOS calls](../specs/jag/cd-bios-calls.md) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3762 — Preserved registers and undocumented waits in CD BIOS calls

- **Question** — Do CD BIOS calls preserve every register outside their documented list, and do the calls without a wait flag wait for the drive?
- **Why it matters** — The columns of the trace, and any later comparison of a title against the documented interface, depend on what a call may change and on whether it may block.
- **What the references say** — The manual lists the registers each call changes, without stating that the others survive, and does not mention the condition codes (`official`). It says that a call that does not return at once waits like the acknowledge call, but not which class `CD_mode`, `CD_osamp`, `CD_setup`, `CD_getoc`, `CD_uread` and the init calls belong to.
- **How it could be settled** — Fill all registers with markers, make each call on a console with a disc, and record the registers, the condition codes and the elapsed time.
- **Current implementation choice** — None yet. The trace design records values and durations and reports no convention violation.
