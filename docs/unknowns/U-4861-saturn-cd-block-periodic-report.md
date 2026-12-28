---
system: saturn
component: "CD block status report"
question: "What is the report phase in each drive state, and does SCDQ continue while a command answer is protected?"
impact: medium
impact_note: "software that polls the response registers without a command"
filed_from: "[CD block](../../crates/top-cdblock/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4861 — CD block periodic report

- **Question** — What cadence and phase apply in pause, seek, scan, standby
  and play? Which register accesses inhibit publication, and do they also
  inhibit the Q interrupt factor?
- **Why it matters** — A host can poll position without issuing another
  command. An intervening report must preserve an unread answer.
- **What the references say** — Sega gives normal intervals of 13.3 ms at
  1× play, 6.7 ms at 2× and at most 16.7 ms otherwise. Communication faults
  can stretch them. Publication resumes on a drive update after the answer
  is read (official, Bulletin #8, correction to CD p. 31).
  [R-10](../research/saturn/cd-block.md#reports-and-sector-visibility)
  compares Mednafen's 16.570 ms idle reload and sector-driven pause updates
  with Ymir's 60 Hz idle rate. Only Mednafen continues SCDQ during an unread
  answer in this comparison (single-source).
- **How it could be settled** — Timestamp and clear SCDQ in each state.
  Compare with CSCT during play. Hold an answer across several expected
  updates, read CR1–CR3, then CR4, and record both HIRQ and the first
  periodic bit after release. Repeat with a partial command write.
- **Current implementation choice** — The independent report clock uses
  one sector period in PLAY and 187,065 ticks at 11,289,600 Hz otherwise.
  A data delivery schedules the next report 17,712 ticks later, following
  the single-source timing in R-10. SCDQ continues while publication waits
  for command completion and a CR4 read. Drive-relative phase remains open.
