---
system: gamecom
component: "Cartridge slots"
question: "What does the Game.com firmware check in a cartridge before it starts it?"
impact: high
impact_note: "no cartridge starts without it"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4450 — Cartridge validation

- **Question** — What does the Game.com firmware check in a cartridge before it starts it?
- **Why it matters** — The launcher validates a cartridge before it starts it.
- **What the references say** — A flash-cartridge author reports 21 address lines, mirroring of smaller ROMs, and a guess that the header is looked for at offset `40000h`. A key-generator README says the firmware runs a check that homebrew must satisfy. A third-party summary of an emulator driver says four 8 KiB windows are banked onto the system ROM or a cartridge. MAME (commit `43299ee947b3`) selects the slot with P3 bits 7..6: `01` is the first slot, `10` the second, and any other value selects none. It leaves the header and the check to the firmware. The homebrew kit (`GameComHDK`, commit `35daac567849`) gives the 32-byte header, and looks for its mark at offsets 0 and `40000h` of an image. It gives four trailing bytes with no meaning and does not describe the check.
- **How it could be settled** — A listing of the external firmware ROM, or homebrew images run on a console with one byte changed at a time.
- **Current implementation choice** — The firmware runs as it is, so its check is the real one. `Cartridge::header` reads the fields for a program that lists cartridges and asks for the mark only. The slot select and the banks follow MAME.
