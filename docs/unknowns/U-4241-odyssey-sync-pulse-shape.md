---
system: odyssey
component: "sync generators and summer"
question: "How wide are the horizontal and vertical sync pulses of the production console, and does the composite signal really have no blanking, equalising or serration pulses?"
impact: medium
impact_note: "where the picture sits on a display, and whether a capture device locks"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4241 — Sync pulse shape

- **Question** — How wide are the horizontal and vertical sync pulses of the production console, and does the composite signal really have no blanking, equalising or serration pulses? The service manual gives the two frequencies (15,734 Hz and 60 Hz) and the pulse amplitude (5 V), and no widths.
- **Why it matters** — The spot delays are measured from the sync edges, so the widths set where the leftmost and topmost positions fall. They also define the signal a composite capture filter or a display model sees.
- **What the references say** — Service manual 6500-7 (`official`, frequencies only). Patents US 3,728,480 and US 3,659,284 give 4 to 5 µs and about 1 ms for the prototypes (`official` for the prototypes only). Reading of the summer schematic: two sync inputs and four spot inputs, nothing else (`inferred`).
- **How it could be settled** — An oscilloscope or composite capture of a real unit; or a circuit simulation of the two oscillator modules with the printed part values.
- **Current implementation choice** — The widths are parameters of `SyncTiming`. The defaults are the prototype values, marked as provisional in the source.
