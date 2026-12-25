---
system: wswan
component: "Bus decode"
question: "What does the processor read from unmapped ports in colour mode, from the holes of the internal address space and from an empty cartridge window?"
impact: resolved
impact_note: "answered by the reference emulator; only programs that read unmapped locations"
filed_from: "[Board decode](../../crates/top-machine-wswan/src/board.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4376 — Open-bus values outside the documented case

- **Question** — What does the processor read from unmapped ports in colour mode, from the internal address range above the RAM a model or mode provides, and from a cartridge window with nothing behind it?
- **Why it matters** — Hardware detection code and some test programs read unmapped locations and compare the value.
- **What the references say** — The WSdev I/O port map says an unmapped port reads `0x90` on the mono chip and on the colour chips in mono mode (single-source). It gives no value for colour mode. The memory map page gives no value for the internal range above 16 KiB on the mono chip or in mono mode, nor for an unpopulated save window.
- **What the reference emulator does** — `single-source (Mesen2)`. An unmapped port reads `0x90` on the mono console and `0x00` on the colour ones, whatever the mode; every port address with bit 8 set is unmapped, and so are the ports without a register: `0x18`, `0x19`, `0x54-0x5F`, `0x61`, `0x63-0x69`, `0x6C-0x6F`, `0x78-0x7F`, `0x9C`, `0x9D`, `0x9F`, `0xA1` and `0xAC-0xAF`, and on the mono console also `0x40-0x53`, `0x60`, `0x62`, `0x6A`, `0x6B` and `0x9E`. The DMA ports of a colour console read zero in mono mode `ref: Mesen2@b9fa69dd:Core/WS/WsMemoryManager.cpp:213-288`, `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:508-562`, `ref: Mesen2@b9fa69dd:Core/WS/APU/WsApu.cpp:194-270`. Memory with nothing behind it reads `0x90` on every model `ref: Mesen2@b9fa69dd:Core/WS/WsMemoryManager.h:73`.
- **How it could be settled** — Read the locations on the three models with `ws-test-suite` style probes.
- **Current implementation choice** — Memory reads `0x90` (`OPEN_MEMORY_VALUE`) and an unmapped port in colour mode `0x00`, as the reference. In mono mode a colour chip answers `0x90`, as WSdev documents, against the reference (`crates/top-machine-wswan/src/board.rs`, `crates/top-wswan/src/model.rs`).
