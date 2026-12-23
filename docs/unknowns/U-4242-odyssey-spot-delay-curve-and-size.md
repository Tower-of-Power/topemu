---
system: odyssey
component: "spot generator"
question: "What is the delay of a spot generator as a function of its control voltage, and what are the nominal width and height of each spot after factory adjustment?"
impact: high
impact_note: "every position on screen"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4242 — Spot delay curve and size

- **Question** — What is the delay of a spot generator as a function of its control voltage, and what are the nominal width and height of each spot after factory adjustment? The module is a delay one-shot followed by a size one-shot on each axis. The schematic prints the parts and the control voltage ranges, but neither the delay curve nor a nominal size.
- **Why it matters** — The curve is the whole feel of the knobs: it decides how far a spot moves per degree of rotation and whether the motion is linear. The size decides every coincidence.
- **What the references say** — Service manual 6500-8 to 6500-10: part values and the voltage ranges 3.6 to 1.8 V (horizontal) and 4 to 2 V (vertical) (`official`). Patent US 3,728,480: 9 to 57 µs and 1.5 to 15.5 ms on the prototype. An RC estimate of the size: 2 to 6 µs wide, 0.7 to 1.7 ms tall (`inferred`). The troubleshooting guide adjusts size by eye, without a number.
- **How it could be settled** — Circuit simulation of module 703493 with the printed values, swept over the control voltage, checked against a capture of a real unit.
- **Current implementation choice** — `top-odyssey` keeps the curve behind one function (`DelayCurve::delay`). Until the derivation exists it interpolates linearly between two end points taken from the prototype ranges, and the source says so.
