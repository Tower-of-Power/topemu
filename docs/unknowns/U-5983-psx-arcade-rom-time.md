---
system: arcade
component: "ROM access time of the PlayStation arcade boards"
question: "How long does the processor of an arcade board wait for the BIOS and for the game ROMs?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5983 — ROM access time of the PlayStation arcade boards

- **Question** — How long does the processor of an arcade board wait for the BIOS and for the game ROMs?
- **Why it matters** — It sets the time from power-on to the first picture, and the length of each load. `ts2` on the Capcom ZN-1 board starts its demonstration at 24.1 s here and at 20.3 s in the comparison.
- **What the references say** — The comparison has no access time at all. Its processor takes one cycle for each instruction, and the delay registers only keep their value (`single-source`, MAME `src/devices/cpu/psx/psx.cpp`). It adds no wait for the ROMs, so its start is earlier than one with waits. It is no measurement of a board. Times from power-on for `ts2`:

  | Event | Here | Comparison | Difference |
  |---|---:|---:|---:|
  | Colour bars of the BIOS | 1.54 s | 0.13 s | 1.40 s |
  | End of the bars, the game starts | 3.88 s | 0.67 s | 3.21 s |
  | Sound logo | 10.23 s | 6.97 s | 3.26 s |
  | Company logo | 14.31 s | 11.05 s | 3.26 s |
  | Title | 18.39 s | 15.06 s | 3.33 s |
  | Demonstration | 24.14 s | 20.34 s | 3.80 s |

  The difference grows in the BIOS, in the copy from the game ROM and in the load of the demonstration. It does not grow while a screen is shown. This rules out the picture rate, the waits of the game and the start of the sound program as the cause.

  The ROM reads in the comparison, multiplied by the access times used here, give these differences. The BIOS sets the registers so that a word takes 29 clocks from the BIOS, 39 from the game ROM and 11 from the country ROM.

  | Part of the start | From the reads | Measured |
  |---|---:|---:|
  | `ts2`, power-on to the colour bars | 1.47 s | 1.40 s |
  | `ts2`, colour bars | 1.90 s | 1.81 s |
  | `ts2`, title to the demonstration | 0.56 s | 0.47 s |

  More than 80 % of this time is for words from the BIOS, instructions included. `glpracr` reads 11.2 million of them instead of 4.3 million. Its reads give 9.7 s until the end of the bars and 1.6 s after that, and its first sound is about 10 s later. So the access time accounts for the difference, and its real length is the open point.
- **How it could be settled** — Film the start of a real board from power-on and measure the time to the colour bars, to their end and to the demonstration. A logic analyser on the select line of a game ROM gives the time of one access.
- **Current implementation choice** — The delay and size registers that the BIOS programs set the time of each access, with the formula of the console ([U-4501](U-4501-psx-bus-wait-cycles.md)). Nothing is added or removed for the arcade boards.
