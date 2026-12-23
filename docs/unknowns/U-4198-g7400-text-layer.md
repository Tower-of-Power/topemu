---
system: odyssey2
component: "Videopac+ G7400"
question: "How are the EF9340 and EF9341 addressed from the processor, what latch holds the per-colour transparency mask and how is it written, what cell grid does this pair use, and what is the matrix of the added keys?"
impact: medium
impact_note: "the whole Videopac+ model"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4198 — G7400: text-layer addressing, transparency latch, cell grid and keyboard

- **Question** — How are the EF9340 and EF9341 addressed from the processor, what latch holds the per-colour transparency mask and how is it written, what cell grid does this pair use, and what is the matrix of the added keys?
- **Why it matters** — It is the difference between the base console and the Videopac+ model; enhanced cartridges show nothing extra without it.
- **What the references say** — Public descriptions say the pair draws a character layer behind the 8245 picture and that a per-colour mask lets it show through (`corroborated`). The select line (port 1 bit 5) is `inferred`. The Thomson data sheet covers the chips (`official`, not yet read); 40 by 25 cells of 8 by 10 pixels is the family figure and `unverified` for this pair.
- **How it could be settled** — Reading the data sheet and the G7400 service manual; then a test cartridge on the reference emulator.
- **Current implementation choice** — Nothing in the tree. Videopac+ is milestone 3 of the plan.
