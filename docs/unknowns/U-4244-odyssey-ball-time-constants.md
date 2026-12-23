---
system: odyssey
component: "ball horizontal drive"
question: "What are the time constants and end voltages of the ball horizontal integrator over the range of the SPEED control, and where does the ball rest when nobody returns it?"
impact: high
impact_note: "ball speed and serve timing in every ball game"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4244 — Ball time constants

- **Question** — What are the time constants and end voltages of the ball horizontal integrator over the range of the SPEED control, and where does the ball rest when nobody returns it? The ball position is the voltage of a 220 µF capacitor charged from a flip-flop output through 2.7 kΩ (1 kΩ on BK12) and the 9 kΩ SPEED control, with 33 kΩ to ground.
- **Why it matters** — It decides how fast the ball crosses the screen, how much it slows near the end, and whether the resting position is on or off the visible picture.
- **What the references say** — Service manual 6500-8 and 6500-11: the parts, the flip-flop levels (0.4 V and 5.4 V on BLAK) and the node range 1.5 to 4.5 V (`official`). Time constant estimate 0.6 to 2.6 s (`inferred`, low: it ignores the loading by the ball generator input).
- **How it could be settled** — Circuit simulation with the printed values; timing of the ball crossing in period film or in a capture.
- **Current implementation choice** — `BallDrive` integrates a first-order lag in integer arithmetic once per line, with the time constant and the two end voltages as parameters. The defaults are the estimates and are marked provisional.
