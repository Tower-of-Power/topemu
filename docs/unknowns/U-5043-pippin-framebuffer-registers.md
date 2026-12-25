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
- **What the references say** — DingusPPC `82aa59be` lists the registers (`devices/video/taos.h:44-90`): address at `0x00`, described as 19 bits in units of 32 bytes at the top of the word, row length at `0x04`, depth at `0x08`. Its scan-out takes only the top 12 bits of the address (`devices/video/taos.cpp:208`), which does not agree with that description. MAME `43299ee9` takes the top 8 bits in units of 2 bytes (`src/mame/apple/taos.cpp:85-121`). A 19-bit field that counts words would give the byte offset as the register shifted right by 11 and reach the 2 MB that MAME says the chip supports; that is a deduction. All readings agree when the buffer starts at zero. ClassicMac `980eb68d` takes the top 12 bits, as DingusPPC does, and is derived from it, so this is not a second vote.
- **How it could be settled** — The values that the ROM writes; a measurement on a console.
- **Current implementation choice** — `video::first_pixel` holds the scale, that of MAME, the reference. `video::row_bytes` holds the row length, on which both agree.
