---
system: cd32
component: "8520 CIA"
question: "What does the 8520 do in the single clocks around a register access: start and load delay, a flag that arrives while ICR is read, and an alarm that is written equal to the counter?"
impact: medium
impact_note: "short timer delays and polling loops can be one or two clocks off"
filed_from: "[8520 CIA](../../crates/top-cia8520/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4961 — 8520 behaviour within single clocks

- **Question** — How many `E` clocks pass between a write to a control register and the first count or the load? Is a source that arrives in the clock in which `ICR` is read reported, kept or lost? Does writing the alarm or the counter so that both are equal request the alarm interrupt? What does a timer counter hold after reset, and what does the unconnected register return?
- **Why it matters** — Firmware and copy loops use the timers for short delays, and an interrupt that is lost while `ICR` is polled hangs a program.
- **What the references say** — Amiga Hardware Reference Manual, appendix F: describes each function but no delays; it says that reset sets the latches to all ones and "all other registers" to zero, without naming the counters (official). The related 6526 is known for a delay of a few clocks in the same situations (recalled, not checked for the 8520).
- **How it could be settled** — Published measurements of the 8520, the CIA test programs of the external suites (ticket R-9), or a test program on real hardware.
- **Current implementation choice** — `crates/top-cia8520`: writes act at once, a read of `ICR` clears what was pending at that moment, only counting raises the alarm, the counters start at all ones, and the unconnected register reads as zero.
