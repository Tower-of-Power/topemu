---
system: dc
component: "AICA timers"
question: "Does a write to a timer register restart its prescaler, and when does the written count take effect?"
impact: low
impact_note: "up to one timer step of jitter in the tempo of a sound driver"
filed_from: "[common registers](../../crates/top-aica/src/common.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5255 — AICA: phase of the timer prescalers

- **Question** — A timer counts once every 1 to 128 samples. Is that division taken from a counter that always runs, or does it start with the write of the register? Does the written count replace the old one at once, or at the next step?
- **Why it matters** — Sound drivers use timer A as their tempo and write it again in every interrupt. A prescaler that restarts makes each period longer than one that runs on.
- **What the references say** — The system architecture document gives the eight divisions and says that the interrupt comes when the count goes from all ones to all zeroes (*official*, high). It says nothing about a write.
- **R-04** — [Timer writes](../research/dc/aica.md#interrupt-service) change the count immediately in Flycast. Replacing the prescale restarts that timer's divider only if the divisor changed (`single-source`).
- **How it could be settled** — Write the timer at different sample phases on a console, both changing and keeping the divisor, and measure the time to the interrupt.
- **Current implementation choice** — One counter of output samples runs from power-on and feeds the three divisions. A written count replaces the old one at once.
