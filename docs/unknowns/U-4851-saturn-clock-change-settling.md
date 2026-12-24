---
system: saturn
component: "SMPC clock change"
question: "How long does a Saturn clock change take, and in which order are the chips reset and released?"
impact: medium
impact_note: "programs that switch the horizontal resolution"
filed_from: "[SMPC](../../crates/top-smpc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4851 — Settling time and order of a Saturn clock change

- **Question** — After CKCHG352 or CKCHG320, when does the clock switch, how long do the video chips, the SCU and the sound chip stay in reset, and when does the NMI reach the master processor?
- **Why it matters** — Programs wait for the NMI and then set all chips up again. Video output has a gap of that length.
- **What the references say** — The SMPC manual (ST-169-R1, table 2.1, p. 12) gives 100 ms plus an open addition as the longest time and lists the chips that are reset (official, upper limit only). Page 18 of the same manual says that the command needs 100 ms or more.
- **How it could be settled** — The reference emulator first (plan ticket R-03); then a console program that times the command with the real-time clock.
- **Current implementation choice** — The crate reports the change as one effect at the end of the command duration.
