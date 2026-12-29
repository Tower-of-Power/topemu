---
system: arcade
component: "Namco C352 clock and DAC"
question: "Which generator outputs and dividers set the MCU, PCM update and DAC latch rates on Systems 11 and 12?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5993 — Namco C352 clock and DAC

- **Question** — Which generator outputs and dividers set the MCU, PCM update and DAC latch rates on Systems 11 and 12?
- **Why it matters** — Voice pitch and command cadence can drift apart even when each sounds plausible alone.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. N 21–23,124–127,751–782 and S 200–206,1173–1218 give different generator and configured rates. A 13–16,338–351 differs on the final divisor.
- **How it could be settled** — Record generator pins, MCU clock, serial bit clock and left/right strobes on identified revisions. Compare sample advances per latch using an authored impulse train.
- **Current implementation choice** — No driver yet. Keep the common comparison inputs and divisor 288 for internal updates. Measure final DAC cadence separately.
