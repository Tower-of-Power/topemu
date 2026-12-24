---
system: coleco
component: "MegaCart"
question: "Does a write to a hot address select a bank?"
impact: low
impact_note: "homebrew that writes near the top of memory"
filed_from: "[top-coleco](../../crates/top-coleco/src/cart.rs) (issue #2818)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4004 — MegaCart write triggers

- **Question** — Does a write to a hot address select a bank?
- **Why it matters** — A write that selects a bank by accident changes the code under the program.
- **What the references say** — The rest is settled (`consensus`): all four emulators decode `$FFC0–FFFF` for every size, mask the low address bits with the bank count and return the new bank (Gearcoleco `src/MegaCartMapper.h:72`, JollyCV `src/jcv_coleco.c:295`, openMSX `src/memory/RomColecoMegaCart.cc:43`, MAME `src/devices/bus/coleco/cartridge/megacart.cpp`). Only Gearcoleco selects on a write (`src/MegaCartMapper.h:109`); the other three select on a read only. Pins: Gearcoleco `b67899a6`, JollyCV `2f2d8569`, openMSX `4a718ba5`, MAME `43299ee9` (see CLEAN-ROOM.md).
- **How it could be settled** — A board on hardware. The slot carries no write signal, so a write should look like a read to the board.
- **Current implementation choice** — A write selects, as in the reference emulator.
