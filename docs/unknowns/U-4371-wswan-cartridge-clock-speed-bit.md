---
system: wswan
component: "System control"
question: "What does bit 0 of port 0x60 select for the cartridge clock?"
impact: low
impact_note: "rate of the clock chip and of the KARNAK timer if a program sets it"
filed_from: "[top-wswan](../../crates/top-wswan/src/system.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4371 — Cartridge clock speed bit

**Question** — What does bit 0 of port 0x60 select for the cartridge clock?

**Why it matters** — The cartridge clock drives the real-time clock transfer and the KARNAK timer.

**What the references say** — The WSdev wiki ("SoC", https://ws.nesdev.org/wiki/SoC, single-source) lists the bit as cartridge clock speed, 0 for 384 kHz and 1 for "6 MHz?" with its own question mark.

**What the reference emulator does** — `single-source (Mesen2)`. The bit is stored with the rest of the port and has no effect `ref: Mesen2@b9fa69dd:Core/WS/WsMemoryManager.cpp:249`.

**How it could be settled** — Measure the cartridge clock pin with the bit set.

**Current implementation choice** — The bit is decoded (`SystemControl2::cartridge_clock_fast`) and has no effect; the clock stays at 384 000 Hz.
