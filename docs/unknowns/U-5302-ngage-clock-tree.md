---
system: ngage
component: "Processor PLL and sleep clock"
question: "Which PLL setting drives the ARM920T and what is the exact sleep clock rate on each deck?"
impact: medium
impact_note: "processor cycles per timer tick and timing across sleep"
filed_from: "[N-Gage research](../research/ngage/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5302 — N-Gage clock tree

- **Question** — Do both decks multiply the 26 MHz reference by four and use a 32,768 Hz sleep clock?
- **Why it matters** — The clock ratio sets the processor budget between timer events. A separate sleep oscillator may keep phase across those events.
- **What the references say** — [Research §2](../research/ngage/README.md#2-hardware-inventory) lines 50–66 gives 104 MHz for the processor (consensus) and 64 Hz for the system timer (official). The multiplier is inferred. The service manual excerpt SM2 says only “32 kHz” (single-source).
- **How it could be settled** — Read the clock configuration and measure the reference and sleep signals on each board.
- **Current implementation choice** — ADR-0094 uses the nominal 104 MHz rate and 1,625,000 clocks per timer tick. It assigns no frequency to the sleep clock.
