---
system: coleco
component: "Roller Controller"
question: "Which ball axis goes to which connector, and what does the JOYSTICK switch position do to ball motion?"
impact: medium
impact_note: "the titles that use the trackball"
filed_from: "[top-coleco](../../crates/top-coleco/src/controller.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4011 — Roller Controller axis per connector and JOYSTICK position

- **Question** — Which ball axis goes to which connector, and what does the JOYSTICK switch position do to ball motion?
- **Why it matters** — The pointer would move on the wrong axis, or joystick-only titles would not respond to the ball.
- **What the references say** — The owner's manual describes the Y cable, the pass-through and the switch, and says swapped plugs give backwards responses. One emulator's documentation maps the horizontal axis to connector 1.
- **How it could be settled** — The reference emulators, or the unit on hardware.
- **Current implementation choice** — Horizontal on connector 1, vertical on connector 2; the hand controllers pass through unchanged in both switch positions.
