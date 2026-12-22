---
system: a7800
component: data bus
question: "What do undriven bits and unpopulated addresses read?"
impact: low
impact_note: accidental reads
filed_from: "[Atari 7800 board specification](../../crates/top-core/src/a7800/board.rs) (S-A78-BUS #577) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1822 — Undriven and unpopulated reads

- **Question** — What does SALLY read from addresses and data bits that no chip drives: the low bits of TIA reads, unpopulated cartridge space and unassigned ranges? MARIA register readback is [U-1804](U-1804-maria-colour-ram-access.md).
- **Why it matters** — Software that reads them, including accidental indexed accesses, behaves differently.
- **What the references say** — js7800 keeps the last bus byte on undriven TIA bits, returns 0 from write-only MARIA registers and `$FF` from unpopulated cartridge space. The MiSTer core keeps the last bus byte everywhere nothing drives. A7800 returns fixed 0 or `$FF` and comments that the value is unknown. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — Read each range on hardware after loading the bus with different values, for example through absolute and indexed accesses with different last bytes.
- **Current implementation choice** — The last bus value is retained on every undriven bit outside MARIA's registers, which read as the MARIA specification says (zero outside `MSTAT` D7). This departs from A7800 only where A7800 states it does not know the value.
