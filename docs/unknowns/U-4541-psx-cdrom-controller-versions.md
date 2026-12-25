---
system: psx
component: "CD-ROM controller"
question: "Which differences between the controller versions can software observe?"
impact: low
impact_note: "version queries and commands that only later versions have"
filed_from: "[CD controller specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4541 — Controller versions

- **Question** — Which differences between the controller versions can software observe?
- **Why it matters** — The console profile selects a version. Some protection code and test programs query it.
- **What the references say** — `psx-spx` ("CDROM Drive") lists the version bytes of the test command and names commands that only exist from version C1 on. It gives no complete list of differences (`doc (psx-spx)`).
- **How it could be settled** — Run every command and test sub-function on each version and compare the responses.
- **Current implementation choice** — The command table accepts every documented command. The PlayStation machine gives each main board one of the version bytes listed for it; the early PU-8 board, which the list does not name, gets those of the PU-7 (`choice`). The version also decides whether the table of contents commands, the region and chip names of the test command and the unlock sequence exist, and which chips are named. Test functions for single parts of the drive answer and do nothing, and memory reads (`60` to `76`) are refused.
