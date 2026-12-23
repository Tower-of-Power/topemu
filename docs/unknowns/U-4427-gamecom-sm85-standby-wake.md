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
- **What the references say** — The Sharp data book says HALT and STOP exist, that the warm-up after STOP is 2^15 to 2^18 main-clock periods selected by two bits of the clock register, and that reset passes through HALT. The pages with the wake-up rules were not read.
- **How it could be settled** — A read of the remaining data book pages, then the SM8521 datasheet.
- **Current implementation choice** — `Sm85::step` does nothing while in standby. The board calls `Sm85::wake`, and `Sm85::interrupt` also leaves standby.
