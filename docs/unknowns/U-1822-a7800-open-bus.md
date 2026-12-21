<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1822 — Undriven and unpopulated reads

- **Question** — What does SALLY read from addresses and data bits that no chip drives: MARIA registers other than `MSTAT`, the low bits of TIA and `MSTAT` reads, unpopulated cartridge space and unassigned ranges?
- **Why it matters** — Software that reads them, including accidental indexed accesses, behaves differently.
- **What the references say** — js7800 keeps the last bus byte on undriven TIA bits, returns 0 from write-only MARIA registers and `$FF` from unpopulated cartridge space. The MiSTer core keeps the last bus byte everywhere nothing drives. A7800 returns fixed 0 or `$FF` and comments that the value is unknown. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — Read each range on hardware after loading the bus with different values, for example through absolute and indexed accesses with different last bytes.
- **Current implementation choice** — The last bus value is retained on every undriven bit. This departs from A7800 only where A7800 states it does not know the value.
