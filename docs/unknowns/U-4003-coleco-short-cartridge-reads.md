---
system: coleco
component: "standard cartridge"
question: "What does a read return from a cartridge select that has no ROM chip, for example `$A000` on an 8 KiB cartridge?"
impact: resolved
impact_note: "software that reads past its own ROM"
filed_from: "[top-coleco](../../crates/top-coleco/src/cart.rs) (issue #2818)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4003 — Reads of a standard cartridge above the end of its ROM

- **Question** — What does a read return from a cartridge select that has no ROM chip, for example `$A000` on an 8 KiB cartridge?
- **Why it matters** — An image shorter than 32 KiB could be mirrored or left undriven.
- **What the references say** — Gearcoleco (`src/StandardMapper.h:80`), JollyCV (`src/jcv_coleco.c:330`) and MAME (`src/devices/bus/coleco/cartridge/std.cpp`) return `$FF` (`consensus`). Pins: Gearcoleco `b67899a6`, JollyCV `2f2d8569`, openMSX `4a718ba5`, MAME `43299ee9` (see CLEAN-ROOM.md).
- **How it could be settled** — Only a hardware check remains: a read test with an 8 KiB and a 16 KiB cartridge.
- **Current implementation choice** — The cartridge does not drive the read and the machine returns `$FF`.
