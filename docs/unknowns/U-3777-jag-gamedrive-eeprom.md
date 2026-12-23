---
system: jag
component: "GameDrive EEPROM"
question: "How does the GameDrive serve cartridge EEPROM accesses, with which busy times, and what happens when no save file is selected?"
impact: low
impact_note: "saves of programs that run from a GameDrive"
filed_from: "[GameDrive](../../crates/top-cart/src/gamedrive.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3777 — GameDrive EEPROM emulation

- **Question** — How does the GameDrive serve cartridge EEPROM accesses, with which busy times, and what happens when no save file is selected?
- **Why it matters** — Saving programs wait for the EEPROM and can detect its size.
- **What the references say** — The host tool selects a save file with one of three sizes: 128, 256 or 512, and 1024 or 2048 bytes (`official`). Nothing describes the console side.
- **How it could be settled** — An EEPROM detection and timing program on a real board, with and without a save file.
- **Current implementation choice** — None yet. Plan: the EEPROM model of ordinary cartridges, with the size that the image needs.
