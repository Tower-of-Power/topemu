---
system: gamecom
component: "SM85CPU standby"
question: "What wakes the SM85CPU from HALT and from STOP, and after how long?"
impact: medium
impact_note: "the firmware idles in standby"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4427 — Wake-up from HALT and STOP

- **Question** — What wakes the SM85CPU from HALT and from STOP, and after how long?
- **Why it matters** — The launcher waits in standby; a missing wake source hangs it.
- **What the references say** — The Sharp data book says HALT and STOP exist, and that the warm-up after STOP is 2^15 to 2^18 main-clock periods selected by two bits of the clock register. MAME (commit `43299ee947b3`) ends HALT on any interrupt request, enabled or not, and treats STOP as an instruction with no effect.
- **How it could be settled** — The SM8521 datasheet, or a test program on a console.
- **Current implementation choice** — `Sm85::step` does nothing while in standby. The board calls `Sm85::wake`, and `Sm85::interrupt` also leaves standby.
