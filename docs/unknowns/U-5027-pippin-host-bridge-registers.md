---
system: pippin
component: "Pippin host bridge"
question: "What do the configuration header of the I/O controller, the address register and the pins of the memory controller read as?"
impact: low
impact_note: "probes at boot"
filed_from: "[Pippin host bridge](../../crates/top-pippin/src/bridge.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5027 — Host bridge registers

- **Question** — What do the configuration header of the I/O controller, the address register and the pins of the memory controller read as?
- **Why it matters** — The ROM and the system software probe the board through these registers.
- **What the references say** — MAME `43299ee9` (`src/mame/apple/bandit.cpp`, `src/devices/machine/pci.cpp`) and DingusPPC `82aa59be` (`devices/common/pci/bandit.cpp`, `devices/ioctrl/grandcentral.cpp`, `devices/memctrl/aspen.cpp`) agree on the vendor, device, revision, class, size of the memory window, board identification and chip revision. They differ on five points. The status register is 0 in MAME and `0x0200` in DingusPPC; the cache line size is 0 and fixed in the first, 8 and writable in the second. MAME returns the address register with its bytes reversed, which looks like an effect of code shared with another bridge; DingusPPC returns what was written. In MAME the memory window needs its command bit; DingusPPC opens the window without it and marks that as a defect. The pin enable register reads 0 in MAME and as written in DingusPPC. Both read the pins and the bank sizes as 0; ClassicMac `980eb68d` returns the bank sizes as written. MAME also shows a host bridge at device 0, which DingusPPC does not. A console was read: the memory controller of an @WORLD with ROM 1.2, after its firmware had started, from the same page as the comments on the firmware (<https://blitter.net/blog/2018/09/24/exploring-the-pippin-roms-part-5-open-firmware/>, read 2026-12-24). The 32 words repeat every `0x80` bytes. Those that are not zero: `0x10` `0x40010000`, `0x14` `0x01000000`, `0x18` `0x45000000`, `0x1C` `0x20000000`, `0x2C` `0x0F800000`, `0x30` `0xF8000000`, `0x34` `0x20000000`, `0x38` `0x20000000`, `0x40` `0x80F30000`. So the board identification, the revision and the repeat are confirmed; the bank sizes and the output pins do not read as 0, unlike in the references, so they are taken to read as written; pin 5 is an output and pins 3, 4, 6 and 7 are high. No reference has the registers `0x1C`, `0x2C` and `0x40`.
- **How it could be settled** — A program on a console that reads these registers; the board's developer note.
- **Current implementation choice** — The header is MAME's. The address register and the pin enable read as written, and so do the pins out and the bank sizes. The pins in read as on the console, with an output pin at the level that software drives. The registers `0x1C`, `0x2C` and `0x40` read as 0. The window needs the command bit. No bridge is visible as a device.
