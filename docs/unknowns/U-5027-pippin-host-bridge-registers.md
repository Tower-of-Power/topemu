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
- **What the references say** — MAME `43299ee9` (`src/mame/apple/bandit.cpp`, `src/devices/machine/pci.cpp`) and DingusPPC `82aa59be` (`devices/common/pci/bandit.cpp`, `devices/ioctrl/grandcentral.cpp`, `devices/memctrl/aspen.cpp`) agree on the vendor, device, revision, class, size of the memory window, board identification and chip revision. They differ on five points. The status register is 0 in MAME and `0x0200` in DingusPPC; the cache line size is 0 and fixed in the first, 8 and writable in the second. MAME returns the address register with its bytes reversed, which looks like an effect of code shared with another bridge; DingusPPC returns what was written. In MAME the memory window needs its command bit; DingusPPC opens the window without it and marks that as a defect. The pin enable register reads 0 in MAME and as written in DingusPPC. Both read the pins and the bank sizes as 0; ClassicMac `980eb68d` returns the bank sizes as written. MAME also shows a host bridge at device 0, which DingusPPC does not.
- **How it could be settled** — A program on a console that reads these registers; the board's developer note.
- **Current implementation choice** — The header is MAME's. The address register and the pin enable read as written, the pins and the bank sizes as 0. The window needs the command bit. No bridge is visible as a device.
