---
system: coleco
component: "hand controller"
question: "Are the stick directions Up, Right, Down, Left on D0 to D3, or the reverse?"
impact: resolved
impact_note: "every title, if wrong"
filed_from: "[top-coleco](../../crates/top-coleco/src/controller.rs) (issue #2818)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4010 — Direction bit order against a hardware read

- **Question** — Are the stick directions Up, Right, Down, Left on D0 to D3, or the reverse?
- **Why it matters** — A wrong order swaps directions in every game.
- **What the references say** — Up on D0, Right on D1, Down on D2, Left on D3 in all four emulators (Gearcoleco `src/definitions.h:462`, JollyCV `src/jcv_coleco.c`, openMSX `src/input/ColecoJoystickIO.cc:86`, MAME `src/mame/coleco/coleco_m.cpp:25`) and in a trace of the logic board redraw (`consensus`). One second-hand table lists the reverse and is wrong. Pins: Gearcoleco `b67899a6`, JollyCV `2f2d8569`, openMSX `4a718ba5`, MAME `43299ee9` (see CLEAN-ROOM.md).
- **How it could be settled** — Only a hardware check remains: one port read.
- **Current implementation choice** — Up, Right, Down, Left on D0 to D3.
