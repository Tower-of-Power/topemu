---
system: wswan
component: "MobileWonderGate (SWJ-SCC001)"
question: "What are the complete byte layouts, header byte 0x01 semantics, error codes, and Suntac D82525GC001 firmware behaviors for the MobileWonderGate UART command protocol?"
impact: medium
impact_note: "required for an accurate host-side MobileWonderGate serial bridge"
filed_from: "[WonderSwan accessories research](../research/wswan/accessories.md) (epic #2951)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4411 — MobileWonderGate UART command payloads and adapter firmware

- **Question** — In the MobileWonderGate 9,600 bps EXT-port binary protocol (`$00` Type, `$01` Unknown, `$02` Length, `$03` Command, `$04+` Payload), what is header byte `$01`, what are the request/response payload layouts and error codes for the undocumented and partially documented commands (`$01:$01`, `$01:$03`, `$01:$04`, `$01:$08`, `$01:$09`, `$01:$0A`, `$02:$01`, `$03:$00`, `$0F:$FF`, and socket commands `$11:$01/$03/$07/$08/$0D/$0E/$0F`), and what firmware runs on the adapter's Suntac `D82525GC001` + `M29W800AT` flash?
- **Why it matters** — Without exact command parameter/reply formats, socket-handle conventions, and timeout/flow-control rules, a serial bridge cannot reliably serve the *MobileWonderGate* browser cartridge (`SWJ-SCC001`) or WonderGate-enabled retail games (*D-1 Tamers*, *Final Lap 2000*, *GunPey EX*, *Lode Runner*, *Star Hearts*).
- **What the references say** — WSdev ("WonderGate", rev 739, `single-source`) identifies the adapter PCB ICs (`Suntac D82525GC001` marked `"CPU?"`, `ST M29W800AT` 8 Mbit flash, `CY7C1021V33` 1 Mbit SRAM), the 145-byte maximum payload, and 20 `Type:Command` IDs, but only documents reply payloads for `$01:$00`, `$01:$02`, `$01:$10`, and `$01:$11`. None of Mesen2 (`b9fa69dd`), ares (`99a40a48`), MAME (`43299ee9`, `hash/wswan.xml:1757-1773` `mobilewg`: "wondergate hardware is not emulated yet"), or Mednafen/Beetle (`77d26500`) emulates the adapter.
- **How it could be settled** — Dump the adapter's `M29W800AT` 8 Mbit NOR flash, capture EXT `MOSI`/`MISO` traffic between a WonderSwan running `SWJ-SCC001` (and WonderGate-enabled titles) and a real MobileWonderGate box, and cross-check against disassembly of the `SWJ-SCC001` browser ROM (`CRC32 80DE367D`, `SHA-1 92d4a6ff6f2b1152d8935025f38f910155e5d709`).
- **Current implementation choice** — Not implemented. Any future WonderGate bridge will live outside `top-core` behind the deterministic serial connection boundary.
