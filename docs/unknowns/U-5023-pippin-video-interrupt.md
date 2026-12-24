---
system: pippin
component: "Pippin interrupts"
question: "Which input of the I/O controller does the video controller drive?"
impact: high
impact_note: "vertical-blank interrupt"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5023 — Interrupt input of the video controller

- **Question** — Which input of the I/O controller does the video controller drive?
- **Why it matters** — The system software counts time and moves the pointer in the vertical-blank interrupt.
- **What the references say** — DingusPPC `82aa59be` has the numbers of every other source. Its video controller records the interrupt enables and never raises one (`devices/video/taos.cpp:164-173`). The two expansion slots use bits `0x1D` and `0x1E` of the interrupt registers.
- **How it could be settled** — The interrupt mask that the ROM and the system software write when they install the vertical-blank handler; a later revision of the reference emulator.
- **Current implementation choice** — No bit is assigned. `map::Interrupt` lists the known ones.
