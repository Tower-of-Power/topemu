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
- **What the references say** — DingusPPC `82aa59be` has the numbers of every other source. Its video controller records the interrupt enables and never raises one (`devices/video/taos.cpp:164-173`). MAME `43299ee9` raises none either (`src/mame/apple/taos.cpp`), and its software list marks 63 titles as working. The vertical sync can be read in both from bit 25 of the pin register at `0x68`: MAME reads 0 during vertical blank, and DingusPPC reads 1 although its comment calls the pin active low. The two expansion slots use bits `0x1D` and `0x1E` of the interrupt registers. ClassicMac `980eb68d` raises one: bit 21 of the interrupt registers of the video controller (`0x78` to `0x90`), delivered to input `0x1C` of the I/O controller (`pippin/hw_display_pippin_taos.c:23`, `pippin/hw_ppc_mac_pippin.c`). Its first version used bit 29 and input `0x1E`. The change to the present values, in commit `a0526b1a57`, is reported to have cured opening videos that stopped without input, but the same commit also corrected the interrupts of the VIA timers, and no source is given for the numbers. The input `0x1C` is free on this board in DingusPPC's list too. The Open Firmware of two consoles, with ROM 1.2 and with ROM 1.3, gives the video controller the interrupt `0x1C` (<https://blitter.net/blog/2018/09/24/exploring-the-pippin-roms-part-5-open-firmware/>, read 2026-12-24). This does not come from an emulator. It settles the input, if the number is that of the interrupt registers, as on the related Macintosh machines (recalled). It does not say which bit of the video controller's own registers raises it.
- **How it could be settled** — The interrupt mask that the ROM and the system software write when they install the vertical-blank handler; a later revision of the reference emulator.
- **Current implementation choice** — `map::VIDEO_INTERRUPT` is `None`, as in both emulators. For vertical blank the machine will do what MAME does: bit 25 of the pin register is 0 during the blank, the interrupt enables can be written and read, and no interrupt reaches the processor. Software that needs a regular interrupt has the VIA timers and the decrementer. `0x1C` with bit 21 is the candidate to test first when a ROM runs. The constant names the input; the bit belongs to the interrupt registers of the video controller, which are still to be written.
