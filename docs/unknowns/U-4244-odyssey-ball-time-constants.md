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
- **What the references say** — Service manual 6500-8 and 6500-11: the parts, the flip-flop levels (0.4 V and 5.4 V on BLAK) and the node range 1.5 to 4.5 V (`official`). From the parts, with the input load of the ball generator (about 34 kΩ to 4.25 V): time constant 0.51 s at the fast end of SPEED and 1.51 s at the slow end; end voltages 0.64 and 4.94 V, and 1.10 and 4.04 V (`inferred`). All four end voltages put the ball outside the picture. The printed 1.5 V is higher than both low ends.
- **How it could be settled** — Timing of the ball crossing in period film or in a capture, and a voltmeter on the horizontal node of a real console.
- **Current implementation choice** — `BallDrive` integrates a first-order lag in integer arithmetic once per line. The time constants and end voltages follow from the printed parts, the load and, for the vertical node, the source resistance of the ENGLISH control. A ball nobody returns leaves the picture and waits there.
