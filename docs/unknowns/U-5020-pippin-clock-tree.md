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
- **What the references say** — Secondary sources give 66 MHz for the processor and no bus clock. DingusPPC `82aa59be` steps the time base at 16.5 MHz (`machines/machinepippin.cpp:77`), so its bus runs at 66 MHz too, and gives the video clock generator a 20 MHz crystal (`devices/video/taos.cpp:41`). The time base steps once per four bus clocks (`MPC603e` manual p. 2-6; selectable `PLL_CFG` ratios include 1:1, 2:1, 3:1, and 4:1). ClassicMac `980eb68d` (derived from DingusPPC, see section 5 of the [research note](../research/pippin/README.md)) uses the same two rates, so it adds no evidence. Apple's technical notes, as reproduced on a wiki, give 66 MHz for the processor and no other clock. The Open Firmware of a console gives 66,000,000 Hz for the processor, 16,500,000 Hz for the time base and 33,333,333 Hz for the expansion bus (<https://blitter.net/blog/2018/09/24/exploring-the-pippin-roms-part-5-open-firmware/>, read 2026-12-24). With one time base step for each four bus clocks, the memory bus runs at 66 MHz, the same as the processor. The numbers are what the firmware says, not a measurement, and at least one is rounded: 33,333,333 is not half of 66,000,000 (it is the rounded PCI 100/3 MHz class). For the full peripheral clock lineage (`31.3344 / 15.6672 / 783,360 Hz` VIA, `32,768 × 64 Hz` Cuda, `45.1584 / 22.5792 MHz` AWACS, `3.6864 / 3.672 MHz` SCC, `50 MHz` MESH, `16.9344 MHz` CD-ROM) see [clocks.md](../research/pippin/clocks.md).
- **How it could be settled** — Board photographs with crystal markings; the developer notes. They would also give the video clocks (U-5040).
- **Current implementation choice** — `top-machine-pippin` runs the processor at 66 MHz and the time base at 16.5 MHz (ADR-0058).
