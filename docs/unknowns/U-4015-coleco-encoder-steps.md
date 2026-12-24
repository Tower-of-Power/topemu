---
system: coleco
component: "controller encoder"
question: "How many quadrature steps does one turn of the steering wheel, the speed roller and the ball give?"
impact: low
impact_note: "how far the host's motion turns a control by default"
filed_from: "[top-session](../../crates/top-session/src/coleco/devices.rs) (issue #3713)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4015 — Encoder steps per turn

- **Question** — How many quadrature steps does one turn of the steering wheel of Expansion Module #2, of the speed roller of the Super Action Controller and of the ball of the Roller Controller give?
- **Why it matters** — The declaration of each unit tells the host how many counts one turn has. It sets how fast a mouse or a stick turns the control. The machine's own behaviour does not depend on it.
- **What the references say** — Neither the owner's manuals nor the controller notes read for this family give a number.
- **How it could be settled** — Count the slots of the encoder disc in each unit, or log pins 7 and 9 over one turn.
- **Current implementation choice** — 64 for all three, a round number and not a measurement: `WHEEL_STEPS_PER_TURN`, `SPEED_ROLLER_STEPS_PER_TURN` and `BALL_STEPS_PER_TURN`.
