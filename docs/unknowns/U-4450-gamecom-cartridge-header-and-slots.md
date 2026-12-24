---
system: gamecom
component: "Cartridge slots"
question: "How does the Game.com select a cartridge slot and a bank, and what does the firmware check in a cartridge header?"
impact: high
impact_note: "no cartridge starts without it"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4450 — Slot select, cartridge header and validation

- **Question** — How does the Game.com select a cartridge slot and a bank, and what does the firmware check in a cartridge header?
- **Why it matters** — The launcher validates a cartridge before it starts it.
- **What the references say** — A flash-cartridge author reports 21 address lines, mirroring of smaller ROMs, and a guess that the header is looked for at offset `40000h`. A key-generator README says the firmware runs a check that homebrew must satisfy. A third-party summary of an emulator driver says four 8 KiB windows are banked onto the system ROM or a cartridge. The bank values, the slot select, the header fields, the icon format and the check are not stated anywhere read. MAME (commit `43299ee947b3`) selects the slot with P3 bits 7..6: `01` is the first slot, `10` the second, and any other value selects none. It leaves the header and the check to the firmware.
- **How it could be settled** — A research read of the reference emulator and of the homebrew kit documentation.
- **Current implementation choice** — `Cartridge` holds the ROM and answers a slot address. No header is read. The slot select is in the `top-gamecom` header and is not modelled yet.
