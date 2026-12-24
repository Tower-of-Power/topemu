---
system: wswan
component: "Serial EEPROM"
question: "How long do the EEPROM operations keep the ready bit low, is the chip write-enabled at power-on, and what happens when the command word does not fit the control bit?"
impact: low
impact_note: "programs that poll the ready bit or write without a write-enable command"
filed_from: "[top-wswan](../../crates/top-wswan/src/eeprom.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4375 — EEPROM busy time and power-on write enable

**Question** — How long do the EEPROM operations keep the ready bit low, is the chip write-enabled at power-on, and what happens when the command word does not fit the control bit?

**Why it matters** — A program that writes without enabling first, or that times the busy period, behaves differently.

**What the references say** — The WSdev wiki ("EEPROM", https://ws.nesdev.org/wiki/EEPROM, single-source) describes the command word, the three operations, the status bits and the protect bit, and gives no duration and no power-on write-enable state. It notes that on ASWAN byte accesses to the odd command port read open bus.

**What the reference emulator does** — `single-source (Mesen2)`. Every operation takes about ten master clocks, which the reference marks as provisional `ref: Mesen2@b9fa69dd:Core/WS/WsEeprom.cpp:127-161`. The chip is write-disabled at power-on, and the boot ROM leaves the internal one enabled `ref: Mesen2@b9fa69dd:Core/WS/WsEeprom.cpp:19-25`. Nothing happens when the command does not fit the control bit or when more than one control bit is set `ref: Mesen2@b9fa69dd:Core/WS/WsEeprom.cpp:176-239`. Protection covers words from `0x30` up `ref: Mesen2@b9fa69dd:Core/WS/WsEeprom.cpp:74-85`. A read clears the data-ready bit on the internal chip only: on the cartridge port the bit stays set `ref: Mesen2@b9fa69dd:Core/WS/WsEeprom.cpp:199-215`.

**How it could be settled** — Time the ready bit with the line counter on hardware; write without a write-enable command after power-up.

**Current implementation choice** — `eeprom::Port` completes every operation at once, starts write-disabled except for the internal part of a machine without a boot ROM, and ignores a command that does not fit the control bit. The pin-level model of `top-cart` replaces the instant completion at integration. The duration stays open: the reference does not claim to know it.
