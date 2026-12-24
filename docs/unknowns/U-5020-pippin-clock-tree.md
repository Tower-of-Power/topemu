---
system: pippin
component: "Pippin board clocks"
question: "What are the crystal frequencies of the Pippin board and the processor-to-bus clock ratio?"
impact: high
impact_note: "rate of the time base and decrementer, and every device clock"
filed_from: "[Pippin research note](../research/pippin/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5020 — Pippin clock tree

- **Question** — What are the crystal frequencies of the Pippin board and the processor-to-bus clock ratio?
- **Why it matters** — Rate of the time base and decrementer, and every device clock.
- **What the references say** — Secondary sources give 66 MHz for the processor and no bus clock. DingusPPC `82aa59be` steps the time base at 16.5 MHz (`machines/machinepippin.cpp:77`), so its bus runs at 66 MHz too, and gives the video clock generator a 20 MHz crystal (`devices/video/taos.cpp:41`). The time base steps once per four bus clocks. ClassicMac `980eb68d` (derived from DingusPPC, see section 5 of the [research note](../research/pippin/README.md)) uses the same two rates, so it adds no evidence. Apple's technical notes, as reproduced on a wiki, give 66 MHz for the processor and no other clock.
- **How it could be settled** — Research ticket R-CLK: the developer notes, or board photographs with crystal markings.
- **Current implementation choice** — No clock is chosen. `Cpu::advance_timebase` takes time base ticks from the board.
