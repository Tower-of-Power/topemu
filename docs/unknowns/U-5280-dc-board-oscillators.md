---
system: dc
component: "Board clocks"
question: "Which ratio does the clock generator apply to the 13.5 MHz crystal for the processor clock?"
impact: medium
impact_note: "the tick grid of ADR-0060"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5280 — Board clocks: oscillators and their relation

- **Question** — The exact ratio between the 13.5 MHz crystal and the processor's input clock, labelled 33.3 MHz.
- **Why it matters** — The processor clock is part of the tick grid of [ADR-0060](../adr/0060-dreamcast-family.md) §2. The numbers of instructions per frame and per sound sample follow from it.
- **What the references say** — The service manual (clock diagram, page 7-2, and the sound and clock generator sheet) shows a 13.5 MHz crystal, X302, on the clock generator IC305 (BU2179F). It gives 33.33 MHz to the processor and 54 MHz to Holly. The 33.8688 MHz audio clock comes from the disc drive, and a 32.768 kHz crystal runs the clock of the sound chip. So the processor and the picture share a crystal and the sound does not. Flycast uses 200 MHz, 27 MHz and 33.8688 MHz. MAME uses 200 MHz, 26.917136 MHz (marked as not known) and 33.8688 MHz. KallistiOS states a measured processor clock of 199,499,520 Hz. Linux sets the module clock to 49,876,504 Hz, which is 199,506,016 Hz for the processor. The reference that either value was measured against is not stated.
- **Class of the evidence** — The pixel and audio clocks are stated, in the service manual. The processor clock is measured: two software measurements on consoles, whose method is not documented. The generator's ratio is inferred from them.
- **How it could be settled** — The datasheet of the BU2179F, or of the W129A that later boards carry. A frequency counter on the processor's clock input. The count of a processor timer over many frames on a console, because both clocks come from X302.
- **Current implementation choice** — ADR-0060 proposes 199.5 MHz: a ratio of 133/54, then 6. It is 2 parts per million from the first measurement and 30 from the second. `top-dc` still declares the nominal 200 MHz.
