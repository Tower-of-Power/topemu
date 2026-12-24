---
system: dc
component: "Board wiring of the SH-4"
question: "Which levels do the mode pins of the processor have, and does its real-time clock have a crystal?"
impact: low
impact_note: "programs that read the bus controller's setup bits or use the processor's own clock"
filed_from: "[machine](../../crates/top-machine-dc/src/machine.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5287 — SH-4: mode pins and the crystal of its real-time clock

- **Question** — (a) The levels of the pins MD7 to MD0 at reset: clock mode, width and type of area 0, byte order, bus master. (b) Whether a 32.768 kHz crystal is connected to the processor's own real-time clock.
- **Why it matters** — (a) The levels can be read in BCR1 and BCR2, and FRQCR starts from the clock mode. (b) Without a crystal the RTC and a timer that counts its output stand still.
- **What the references say** — The hardware manual of the SH7750 gives the meaning of each pin (*official*). The clocks of the board ([U-5280](U-5280-dc-board-oscillators.md)) are 6, 3 and 1.5 times the input, which is clock mode 5. The console is little endian and the processor is the only bus master. Of the crystals, the notes on the service manual in U-5280 name one of 32.768 kHz, at the sound chip. The width and the type of area 0 were not found in a document.
- **How it could be settled** — The circuit diagram in the service manual. A program on a console that prints BCR1, BCR2 and FRQCR early, and R64CNT twice.
- **Current implementation choice** — The pins are `A5`: master, area 0 multiplexed with 64 bits, little endian, clock mode 5. The width and the type are a guess. The RTC has no crystal and its time stands still.
