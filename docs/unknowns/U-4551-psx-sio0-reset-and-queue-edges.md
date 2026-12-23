---
system: psx
component: "Controller and memory card port"
question: "Which registers does the reset bit of the control register clear, what does the data register return when the receive queue is empty or when it is read 16 or 32 bits wide, and how does the timer field of the status register count?"
impact: low
impact_note: "hardware test programs; the firmware driver does not depend on these cases"
filed_from: "[controller port specification](../../crates/top-psx/src/sio0.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4551 — Controller port reset and queue edge cases

- **Question** — Which registers does the reset bit of the control register clear, what does the data register return when the receive queue is empty or when it is read 16 or 32 bits wide, and how does the timer field of the status register count?
- **Why it matters** — The firmware driver uses byte reads, waits for the acknowledge interrupt and never reads an empty queue. Test programs and a few unusual programs do.
- **What the references say** — The community hardware specification says the reset bit resets "most registers" to zero without a list. It says an empty queue returns the most recent byte or zero, that wide reads show later queue entries and remove one or four entries, and it marks the timer field of the status with a question mark, as a 15 to 21 bit timer that counts down at the system clock (`doc (psx-spx)`).
- **How it could be settled** — A hardware test that writes every register, sets the reset bit and reads them back; and one that reads the data register at each width with a known queue.
- **Current implementation choice** — A reset clears every register and flag and ignores the other bits of the same write. An empty queue reads zero. Only byte reads exist. The timer field reads zero.
