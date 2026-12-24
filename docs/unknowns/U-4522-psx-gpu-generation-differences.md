---
system: psx
component: "graphics"
question: "Which differences exist between the early and the later graphics chip besides the documented ones?"
impact: low
impact_note: "last-digit colour differences on the first console models"
filed_from: "[PlayStation research note](../research/psx/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4522 — Differences between the two graphics chips

- **Question** — Which differences exist between the early and the later graphics chip besides the documented ones?
- **Why it matters** — The console profile selects the chip. A missing difference shows as wrong low colour bits on the first models.
- **What the references say** — `psx-spx` ("GPU versions") lists the rounding of modulated textures, flipped rectangles, the version query, the memory type and a defect of the fill command on the early chip. It does not say that the list is complete (`doc (psx-spx)`).
- **How it could be settled** — Run the same drawing tests on both generations and compare video RAM.
- **Current implementation choice** — The graphics crate models the register differences the list names: the width of the drawing area fields, the texture page and flip bits, the version query, status bit 13 and command `03`. It also models the rounding of modulated textures and the missing rectangle flips. The defect of the fill command is not modelled.
