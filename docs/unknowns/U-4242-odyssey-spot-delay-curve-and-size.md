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
- **What the references say** — Service manual 6500-8 to 6500-10: the parts, and the voltages 3.6 to 1.8 V (horizontal) and 4 to 2 V (vertical) (`official`). The delay stage solved from those parts puts these voltages at 8.6 and 54.6 µs and at 0.9 and 14.6 ms after the start of sync (`inferred`). Patent US 3,728,480 gives 9 to 57 µs and 1.5 to 15.5 ms for the prototype, so the printed voltages look like the edges of the picture. A time-stepped simulation with exponential junctions is up to 1.6 µs and 0.6 ms shorter. Part tolerances of 10 % (capacitors) and 5 % (resistors) and 0.05 to 0.1 V on the junctions move the right edge between 45 and 66 µs. Sizes over the travel of the trimmers: 2.4 to 6.9 µs wide, 0.8 to 1.9 ms tall. The player dividers alone reach further than the printed voltages: with the input load of the module, about 1.3 to 3.9 V and 1.4 to 4.4 V.
- **How it could be settled** — Only a real console can settle the rest: where the factory left the trimmers, how far the knobs reach past the picture, and the exact curve of one unit.
- **Current implementation choice** — `DelayCurve` reads the tables of `tools/odyssey_derive.py`. A control voltage above 3.75 V (horizontal) or 4.07 V (vertical) starts no pulse and the spot is not in the picture. Every trimmer stands at the middle of its travel: 4.7 µs and 1.3 ms. The knobs span the printed voltages, not the wider range of the dividers.
