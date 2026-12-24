---
system: psx
component: "Controller and memory card port"
question: "Which registers does the reset bit of the control register clear, and how does the timer field of the status register count?"
impact: low
impact_note: "hardware test programs; the firmware driver does not depend on these cases"
filed_from: "[controller port specification](../../crates/top-psx/src/sio0.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4551 — Controller port reset and status timer

- **Question** — Which registers does the reset bit of the control register clear, and how does the timer field of the status register count?
- **Why it matters** — The firmware driver writes every register after a reset and does not read the timer. Hardware tests may.
- **What the references say** — The community hardware specification says the reset bit resets "most registers" to zero without a list. It marks the timer field of the status with a question mark, as a 15 to 21 bit timer that counts down at the system clock (`doc (psx-spx)`).
- **How it could be settled** — A hardware test that writes every register, sets the reset bit and reads them back; and one that reads the status on consecutive clocks.
- **Current implementation choice** — A reset clears every register and flag and ignores the other bits of the same write. The timer counts down at the system clock from half the bit time; a reload value of zero stops it.
