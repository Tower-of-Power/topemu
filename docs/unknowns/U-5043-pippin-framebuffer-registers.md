---
system: pippin
component: "Pippin video"
question: "How is the frame-buffer address scaled in its register, and what do the undecoded control bits do?"
impact: medium
impact_note: "the picture when the buffer does not start at the beginning of the memory"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5043 — Frame-buffer registers

- **Question** — How is the frame-buffer address scaled in its register, and what do the undecoded control bits do?
- **Why it matters** — The picture when the buffer does not start at the beginning of the memory.
- **What the references say** — DingusPPC `82aa59be` lists the registers (`devices/video/taos.h:44-90`): address at `0x00`, described as 19 bits in units of 32 bytes at the top of the word, row length at `0x04`, depth at `0x08`. Its scan-out takes only the top 12 bits of the address (`devices/video/taos.cpp:208`), which does not agree with that description.
- **How it could be settled** — The values that the ROM writes; a measurement on a console.
- **Current implementation choice** — `video::scan_out_line` takes the offset and depth as arguments.
