---
system: saturn
component: "CD block status report"
question: "At what period does the CD block write its periodic status report in each drive state, and when does it yield to a command response?"
impact: medium
impact_note: "software that polls the response registers without a command"
filed_from: "[CD block](../../crates/top-cdblock/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4861 — CD block periodic report

- **Question** — How often is the periodic report written while the drive is paused, playing, seeking and scanning? Does it overwrite a command response the host has not read yet, and which interrupt factor accompanies it?
- **Why it matters** — Software reads the drive position from the registers without sending a command and expects it to advance at the drive's rate.
- **What the references say** — The CD Communication Interface manual describes the periodic report and its flag (official) without the period per state (unknown).
- **How it could be settled** — Plan ticket R-10 for the reference emulator's model; a console program that logs the registers against the SH-2 timers in each drive state.
- **Current implementation choice** — The crate can compose the report words and never writes them by itself yet (plan ticket CDB-04).
