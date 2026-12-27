---
system: wswan
component: "Pocket Challenge V2 console variant"
question: "What exact power-on register/port state, unpopulated internal EEPROM readback, and ROM boot-vector conventions apply to the Benesse Pocket Challenge V2 hardware?"
impact: medium
impact_note: "future standalone Pocket Challenge V2 system launch and boot without firmware"
filed_from: "[top-wswan::keys](../../crates/top-wswan/src/keys.rs) (epic #2951)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4388 — Pocket Challenge V2 hardware startup state and absent EEPROM behaviour

**Question** — On a real Benesse Pocket Challenge V2 (which uses the ASWAN SoC
with key-matrix output row 1 pin-strapped high and no internal 93LC46 EEPROM):
1. What do reads and writes to the internal EEPROM ports `0xBA`-`0xBE` return
   when no physical EEPROM chip is populated on the PCB?
2. What exact CPU register and I/O port state does the ASWAN boot ROM leave
   when jumping to `4000:0010` via the row-1 pin-strap override (before boot
   ROM lockout and before LCD enable)?
3. Do all commercial Pocket Challenge V2 cartridges use KARNAK (footer byte 13
   equal to `0x00`), or do any use plain Bandai 2001/2003 without KARNAK?

**Why it matters** — Running Pocket Challenge V2 cartridges without an ASWAN
boot ROM image requires accurate post-pin-strap state and absent-EEPROM
port semantics, and desktop support requires a separate system/control profile
for the 9-button educational keypad.

**What the references say** —
- [WSdev, Boot ROM](https://ws.nesdev.org/wiki/Boot_ROM) documents that forcing
  key output row 1 high triggers an early jump to `4000:0010` after the
  cartridge self-test, before boot ROM lockout and with the LCD still off, and
  notes that pin-strapped startup state is close to console power-on without
  listing exact register values (`single-source (WSdev)`).
- [WSdev, Keypad](https://ws.nesdev.org/wiki/Keypad) documents the 9-button
  Pocket Challenge V2 matrix (Clear/Circle/Pass, View/Esc/Right, Left/Down/Up)
  with bit 1 tied high (`single-source (WSdev)`).
- [WSdev, ROM header](https://ws.nesdev.org/wiki/ROM_header) and
  [WSdev, KARNAK](https://ws.nesdev.org/wiki/KARNAK) note that footer byte 13
  is `0x00` for both Bandai 2001 and KARNAK and that `.pc2` is used externally
  to identify Pocket Challenge V2 images (`single-source (WSdev)`).
- `ref: ares@99a40a48:ares/ws/system/system.cpp:161-167`,
  `ares/ws/cpu/keypad.cpp:41-62` and
  `mia/medium/pocket-challenge-v2.cpp:1-9` omit the internal EEPROM on Pocket
  Challenge V2, force bit 1 high in port `0xB5`, recognize `.pc2`/`.pcv2`, and
  always select KARNAK for Pocket Challenge V2 media (`single-source (ares)`).

**How it could be settled** — Dump the post-jump CPU registers, I/O ports and
`0xBA`-`0xBE` EEPROM reads from a small test cartridge executed via the
`4000:0010` entry point on real Pocket Challenge V2 hardware, and audit PCB
photos across the Pocket Challenge V2 library.

**Current implementation choice** — Model the KARNAK mapper (`Mapper::Karnak`)
and Pocket Challenge V2 key-matrix/pin-strap logic in `top-wswan` and
`top-machine-wswan` (including `Cartridge::from_pcv2_rom`), while keeping the
WonderSwan desktop/library identifier refusing `.pc2` and `.pcv2` images as
`Foreign::OtherSystem("Pocket Challenge V2")` until a dedicated desktop system
and keypad profile are declared.
