---
system: wswan
component: "Tanita mama Mitte' (MM-280)"
question: "How is the IR hardware on the mama Mitte' cartridge (WSS-0001-T) wired to Bandai 2003, and what infrared protocol does the Tanita scale transmit?"
impact: low
impact_note: "single niche non-game health cartridge (MM-280)"
filed_from: "[WonderSwan accessories research](../research/wswan/accessories.md) (epic #2951)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4415 — Tanita mama Mitte' cartridge IR interface and scale protocol

- **Question** — On the Tanita *mama Mitte'* cartridge (`MM-280`, PCB `WSS-0001-T`), how are `LED1` and any IR photodiode/receiver components wired to the `BANDAI 2003` mapper (e.g., GPO ports `$CC`/`$CD` or cartridge `/IRQ`), and what carrier, framing, and data fields does the paired Tanita bathroom scale transmit?
- **Why it matters** — Required only if TopEmu ever adds a virtual Tanita scale input for *mama Mitte'* (`CRC32 F366172E`, `SHA-1 196190b24297008ab4e48b418ff29b2f8d4bc610`).
- **What the references say** — MAME (`43299ee9`, `hash/wscolor.xml:1302-1320` `mamamit`, `single-source`) documents PCB `WSS-0001-T` with `BANDAI 2003`, 1 MiB `29LV800TA` flash ROM (`CRC32 F366172E`), 32 KiB SRAM, 32 kHz crystal + RTC, two unidentified chips (`u2`, `u4`), and `led1`, marking the set `supported="no"`. `remy/ws-pcb-db` (`1c56a2a9`, `Sheet2.csv:250`) independently records PCB `WSS-0001-T` with SRAM save (and flash CRC32 `CC5ABF8D`). No public schematic, GPO wiring note, or IR scale capture exists in WSdev or any reference emulator.
- **How it could be settled** — Identify `u2` and `u4` and trace the `WSS-0001-T` PCB, inspect the `MM-280` ROM's scale-receive routine, and capture an IR transmission from a paired Tanita scale.
- **Current implementation choice** — Not implemented.
