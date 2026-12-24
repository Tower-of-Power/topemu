---
system: pippin
component: "Pippin interrupts"
question: "Which input of the I/O controller does the video controller drive?"
impact: medium
impact_note: "vertical-blank interrupt"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5023 — Interrupt input of the video controller

- **Question** — Which input of the I/O controller does the video controller drive?
- **Why it matters** — The system software counts time and moves the pointer in the vertical-blank interrupt.
- **What the references say** — DingusPPC `82aa59be` has the numbers of every other source. Its video controller records the interrupt enables and never raises one (`devices/video/taos.cpp:164-173`). MAME `43299ee9` raises none either (`src/mame/apple/taos.cpp`), and its software list marks 63 titles as working. The vertical sync can be read in both from bit 25 of the pin register at `0x68`: MAME reads 0 during vertical blank, and DingusPPC reads 1 although its comment calls the pin active low. The two expansion slots use bits `0x1D` and `0x1E` of the interrupt registers.
- **How it could be settled** — The interrupt mask that the ROM and the system software write when they install the vertical-blank handler; a later revision of the reference emulator.
- **Current implementation choice** — `map::VIDEO_INTERRUPT` is `None`, as in both emulators. For vertical blank the machine will do what MAME does: bit 25 of the pin register is 0 during the blank, the interrupt enables can be written and read, and no interrupt reaches the processor. Software that needs a regular interrupt has the VIA timers and the decrementer. When the input is found, that constant is the only edit.
