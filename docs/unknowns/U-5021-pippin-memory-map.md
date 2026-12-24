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
- **What the references say** — DingusPPC `82aa59be` decodes the units listed in the board specification. No Apple document with addresses was found. MAME `43299ee9` has the same map for the units that both decode, and adds the flash storage at `0x40000000` (U-5080). Its driver credits the DingusPPC team, so this is not a second measurement.
- **How it could be settled** — The Apple developer notes for the Pippin and for the PCI Power Macintosh boards; a dump of the map from a console.
- **Current implementation choice** — `map::decode` follows the reference. Addresses it does not decode are `Region::Unknown`.
