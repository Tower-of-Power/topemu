---
system: coleco
component: "controller encoder"
question: "How long are the interrupt pulse and the D7 pulse, and which physical rotation reads 0 on D5?"
impact: medium
impact_note: "steering, speed roller and trackball titles"
filed_from: "[top-coleco](../../crates/top-coleco/src/controller.rs) (issue #2818)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4009 — Encoder pulse lengths and direction sign

- **Question** — How long are the interrupt pulse and the D7 pulse, and which physical rotation reads 0 on D5?
- **Why it matters** — Software counts interrupts and samples D5 inside the handler. A pulse that is too long interrupts twice, one that is too short is lost while interrupts are off.
- **What the references say** — Settled (`consensus`): while turning, D4 reads 0 and D5 is 0 one way and 1 the other, in joystick mode only (Gearcoleco `src/Input.cpp`, JollyCV `src/jcv_coleco.c:97`, MAME `coleco.cpp:501`), and D7 reads 0 at rest. MAME alone models the one-shot: D7 high for 500 us and the interrupt for 11 us from its rising edge, both marked there as not measured, restarted by a new edge (`coleco.cpp:367-385`). Gearcoleco and JollyCV raise the interrupt when software reads the port. The host input conventions disagree on the sign. Pins: Gearcoleco `b67899a6`, JollyCV `2f2d8569`, openMSX `4a718ba5`, MAME `43299ee9` (see CLEAN-ROOM.md).
- **How it could be settled** — A logic capture of pin 9, D7 and the interrupt line on a console with a Super Action Controller.
- **Current implementation choice** — A falling edge of pin 9 fires; 500 us on D7 and 11 us on the interrupt line; a new edge restarts both.
