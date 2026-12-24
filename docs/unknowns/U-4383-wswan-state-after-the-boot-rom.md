---
system: wswan
component: "Boot ROM"
question: "What are DX, the panel timing ports of the SwanCrystal, the lock-out stub in RAM, the current line and the EEPROM counters when the boot ROM starts a cartridge?"
impact: low
impact_note: "only programs that read registers, RAM or the line counter before setting them"
filed_from: "[top-machine-wswan](../../crates/top-machine-wswan/src/boot.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4383 — State the boot ROM leaves

**Question** — What are DX, the panel timing ports of the SwanCrystal, the lock-out stub in RAM, the current line and the EEPROM counters when the boot ROM starts a cartridge?

**Why it matters** — A start without the boot ROM has to supply them. A program that takes a random seed from one of them would always get the same one.

**What the references say** — The WSdev wiki ("Boot ROM", https://ws.nesdev.org/wiki/Boot_ROM, single-source) was measured on a SwanCrystal and asks for tests on the other two models. It guesses that DX is the start counter of the EEPROM. It places the stub at 0x0400, 13 bytes on the mono console and 11 on the colour ones, and says what the stub does but not its bytes. It says that ports 0x70 to 0x77 of the SwanCrystal come from the EEPROM, without the place or the values. It does not give the line. The "Internal EEPROM" page lists a start counter and a cartridge change counter without their byte order.

**What the reference emulator does** — DX is 5 on the mono console and 1 on the others. The program starts on line 26, clock 53, or line 127, clock 232. The RAM has no stub, the counters stay as they are, and SI is 0x0435 where the wiki has 0x0457 `ref: Mesen2@b9fa69dd:Core/WS/WsConsole.cpp:210-298`.

**How it could be settled** — Dump the registers, the first 4 KiB of RAM and port 0x02 at the first instruction of a cartridge on each model, on two starts in a row.

**Current implementation choice** — The registers of the wiki, with DX from the reference emulator. The machine starts at clock 0 of line 0, without the stub, leaves ports 0x70 to 0x77 at zero, and does not touch the counters.
