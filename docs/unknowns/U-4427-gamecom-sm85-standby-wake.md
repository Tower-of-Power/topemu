---
system: gamecom
component: "SM85CPU standby"
question: "What wakes the SM85CPU from HALT and from STOP, and after how long?"
impact: resolved
impact_note: "the firmware idles in standby"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4427 — Wake-up from HALT and STOP

- **Question** — What wakes the SM85CPU from HALT and from STOP, and after how long?
- **Why it matters** — The launcher waits in standby; a missing wake source hangs it.
- **What the references say** — Sharp's SM8521 data sheet (pp. 19, 25, 27, 28): an interrupt request that its enable bit lets through ends HALT and STOP, whether the core accepts it or not. In STOP the main oscillator and everything it drives stand still, so the external pin and what the sub oscillator drives can wake the chip. The warm-up of 2^15 to 2^18 main periods follows a wake from STOP. HALT ends at once. STOP with the speed-change bit set changes the clock instead.
- **How it could be settled** — Answered by the data sheet. A test program on a console would confirm it.
- **Current implementation choice** — `Board::step` wakes the core on an enabled request and runs the warm-up. The external pin is not connected.
