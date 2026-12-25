---
system: wswan
component: "System control"
question: "Does bit 0 of port 0xAC power the console off, and how does it relate to port 0x62 bit 0?"
impact: low
impact_note: "power-off request reported to the session"
filed_from: "[top-wswan](../../crates/top-wswan/src/system.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4366 — Power-off through port 0xAC

**Question** — Does bit 0 of port 0xAC power the console off, and how does it relate to port 0x62 bit 0?

**Why it matters** — A program that powers the console off would otherwise keep running.

**What the references say** — The WSdev wiki ("I/O port map", https://ws.nesdev.org/wiki/I/O_port_map, single-source) lists port 0xAC as "power off" with a question mark on its access type. The "SoC" page (https://ws.nesdev.org/wiki/SoC) documents port 0x62 bit 0 as the power-off request on the colour chips, effective when the processor halts afterwards, and says 0xAC bit 0 "seems to also shut down the console".

**What the reference emulator does** — `single-source (Mesen2)`. Port `0xAC` has no behaviour. Port `0x62` bit 0 is a request that takes effect at the next `HLT`, after which no interrupt wakes the processor `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:822-830`, `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:47-51`, `ref: Mesen2@b9fa69dd:Core/WS/WsMemoryManager.cpp:339`.

**How it could be settled** — Write the bit on each chip with and without a following halt.

**Current implementation choice** — Only port 0x62 bit 0 is decoded (`SystemControl3::power_off`). Port 0xAC has a name in `map::port` and no behaviour.
