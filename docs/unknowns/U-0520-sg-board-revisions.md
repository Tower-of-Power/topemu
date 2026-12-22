---
system: sg1000 / sc3000
component: "SG board revisions"
question: "Which SG board revisions share discrete-chip timing?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0520 · Which SG board revisions share discrete-chip timing?

**Why it matters.** Regional clocks set Z80/video phase and audio pitch. The late II uses a different audio/video device.

**Evidence.** [ConsoleMods board survey](https://consolemods.org/wiki/SG-1000:SG-1000_Model_Differences) identifies 171-5141, 171-5168 and 171-5185 by their populated chips (board photographs, `hw-measured`). Its [video survey](https://consolemods.org/wiki/SG-1000:Video_Output_Notes) identifies a 9929 on the New Zealand Grandstand (`single-source`). The SC service manual §4-1 establishes the separate 3.58 MHz PAL SC oscillator (`official`), but does not identify a Grandstand clock.

**How to settle it.** Photograph the Grandstand oscillators and measure CPU, PSG and VDP clocks together. On each II PCB run identical noise, palette and port-spacing sweeps.

**Current choice.** Specify the discrete NTSC and documented SC profiles. The Grandstand oscillator and integrated-II equivalence are unknown. Stage 1 only. No implementation or hack introduced.
