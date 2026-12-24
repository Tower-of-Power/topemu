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

- **Question** — What is the exact interval of the periodic report while the drive is paused, seeks, scans or stands still, and at which point of a sector does the report come while it plays?
- **Why it matters** — Software reads the drive position from the registers without sending a command and expects it to advance at the drive's rate.
- **What the references say** — A correction to page 31 of the CD Communication Interface manual in the technical bulletins (June 2, 1995) gives 13.3 ms at standard speed, 6.7 ms at double speed and 16.7 ms or less otherwise, and says that the report is not updated between a command and the read of its answer (official). The reference emulator uses 16.57 ms outside play (reading).
- **How it could be settled** — A console program that logs the registers and the SCDQ factor against the SH-2 timers in each drive state.
- **Current implementation choice** — One sector time during play and 16.57 ms otherwise. A read of CR4 counts as the read of the answer. The report runs on its own clock until the drive model exists (plan ticket CDB-05).
