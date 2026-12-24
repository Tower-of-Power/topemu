---
system: pippin
component: "Pippin board memory map"
question: "Is the memory map of the reference emulator that of the Pippin hardware?"
impact: low
impact_note: "registers or mirrors that the reference does not decode"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5021 — Memory map

- **Question** — Is the memory map of the reference emulator that of the Pippin hardware?
- **Why it matters** — Registers or mirrors that the reference does not decode would be missed.
- **What the references say** — DingusPPC `82aa59be` decodes the units listed in the board specification. No Apple document with addresses was found. MAME `43299ee9` has the same map for the units that both decode, and adds the flash storage at `0x40000000` (U-5080). Its driver credits the DingusPPC team, so this is not a second measurement. The Open Firmware of two consoles lists these units, at the same addresses: ROM `0xFFC00000`, video registers `0xF0800000`, frame buffer `0xF0000000`, expansion bus from `0xF2000000`, I/O controller at `0xF3000000` as device 16, memory controller `0xF8000000`, and inside the I/O controller the serial chip `0x13000`, audio `0x14000`, floppy `0x15000`, VIA `0x16000`, MESH `0x18000` and parameter RAM `0x1D000` (<https://blitter.net/blog/2018/09/24/exploring-the-pippin-roms-part-5-open-firmware/>, read 2026-12-24). It lists no flash storage and nothing at `0x10000`.
- **How it could be settled** — The Apple developer notes for the Pippin and for the PCI Power Macintosh boards; a dump of the map from a console.
- **Current implementation choice** — `map::decode` follows the reference. Addresses it does not decode are `Region::Unknown`.
