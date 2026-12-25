---
system: coleco
component: "cartridge boards"
question: "How do the Opcode Super Game Cartridge and the board with battery SRAM decode their banks and save memory?"
impact: medium
impact_note: "titles on those two boards"
filed_from: "[top-coleco](../../crates/top-coleco/src/cart.rs) (issue #2818)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4012 — Opcode board and battery SRAM board

- **Question** — How do the Opcode Super Game Cartridge and the board with battery SRAM decode their banks and save memory?
- **Why it matters** — Images for these boards do not run on the three boards modelled today.
- **What the references say** — Opcode board: JollyCV and Gearcoleco use four 8 KiB windows whose bank registers are written at `$FFFC–FFFF`: register 3 is the window at `$8000`, registers 0, 1 and 2 are those at `$A000`, `$C000` and `$E000` (JollyCV `src/jcv_coleco.c`, Gearcoleco `src/OCMMapper.h`). Both start with bank 0 at `$8000` and bank 2 at `$C000`, but JollyCV starts with banks 1 and 3 at `$A000` and `$E000` and Gearcoleco with 3 and 1. Only Gearcoleco models an EEPROM on it. SRAM board: both give 2 KiB repeated over `$E000–FFFF`. Pins: Gearcoleco `b67899a6`, JollyCV `2f2d8569`, openMSX `4a718ba5`, MAME `43299ee9` (see CLEAN-ROOM.md).
- **How it could be settled** — Reading both implementations in full for a behaviour specification, then a board on hardware.
- **Current implementation choice** — Not modelled; an image for them is refused or gets the wrong board. No plan ticket covers them yet.
