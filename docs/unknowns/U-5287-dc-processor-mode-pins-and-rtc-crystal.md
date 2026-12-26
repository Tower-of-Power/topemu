---
system: dc
component: "Board wiring of the SH-4"
question: "Which levels do the mode pins of the processor have, and does its real-time clock have a crystal?"
impact: resolved
impact_note: "programs that read the bus controller's setup bits or use the processor's own clock"
filed_from: "[machine](../../crates/top-machine-dc/src/machine.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5287 — SH-4: mode pins and the crystal of its real-time clock

- **Question** — (a) The levels of the pins MD7 to MD0 at reset: clock mode, width and type of area 0, byte order, bus master. (b) Whether a 32.768 kHz crystal is connected to the processor's own real-time clock.
- **Why it matters** — (a) The levels can be read in BCR1 and BCR2, and FRQCR starts from the clock mode. (b) Without a crystal the RTC and a timer that counts its output stand still.
- **Resolution (R-01)** — Sega, *Dreamcast / Dev.Box System Architecture*, 2 September 1999, §2.2.3 tables 2-5 and 2-6 (p. 22, `official`) gives MD7–MD0 as `1010 0101`. The SH-4 is bus master, area 0 is multiplexed and 64 bits wide, byte order is little-endian and the clock mode is 5. Sega notes that MD7 and MD6 may vary with the manufacturing process. This result applies to the documented processor.
- **RTC wiring** — The [VA0 CPU and DRAM drawing](https://github.com/luckyseoul/dreamcast-docs/blob/95e615b18bea66a909ffce52f30a5f56adc4b02c/files/service/Sega_Dreamcast_VA0_CPU_and_DRAM_Schematic.pdf) shows a pull-up through R147 at IC101 EXTAL2 and no connection at XTAL2 (`official`). There is no processor RTC crystal on that board. Sega §2.2.3 requires software to stop the SH-4 RTC and excludes its output as a TMU source. The 32.768 kHz crystal in §4.2.3 belongs to AICA.
- **Console check** — Read BCR1, BCR2 and FRQCR at reset and sample R64CNT twice. Record the board revision and processor marking for comparison with the documented configuration.
- **Current implementation choice** — The machine uses `A5` and leaves the SH-4 RTC stopped. Both agree with the documented configuration.
