---
system: wswan
component: "Cartridge footer"
question: "Is the save RAM of footer type 0x01 8 KiB or 32 KiB?"
impact: low
impact_note: "size of the save file for that type"
filed_from: "[top-wswan](../../crates/top-wswan/src/cart.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4368 — Save RAM size for footer type 0x01

**Question** — Is the save RAM of footer type 0x01 8 KiB or 32 KiB?

**Why it matters** — The save file size and the mirroring of the save window depend on it.

**What the references say** — The WSdev wiki ("ROM header", https://ws.nesdev.org/wiki/ROM_header, single-source) says the value is commonly documented as 64 kbit but that every known board with it carries a 256 kbit chip.

**What the reference emulator does** — `single-source (Mesen2)`. Types 0x01 and 0x02 both give 32 KiB `ref: Mesen2@b9fa69dd:Core/WS/WsConsole.cpp:57-71`.

**How it could be settled** — Board photographs or a mirroring test on a cartridge of that type.

**Current implementation choice** — `SaveType::from_code` gives 32 KiB for 0x01 and 0x02.
