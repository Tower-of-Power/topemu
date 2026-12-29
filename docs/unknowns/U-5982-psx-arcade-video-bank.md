---
system: arcade
component: "Arcade GPU high rows"
question: "Which v2 and v2b operations can access row 512 when GP1(09).0 is clear or set?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5982 — Arcade GPU high rows

- **Question** — Which v2 and v2b operations can access row 512 when GP1(09).0 is clear or set?
- **Why it matters** — POST, image uploads and rendering can pass on aliased data.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. G 372–400,682,801–813,949–951 supports a texture gate. M 459–481,3116–3134,3296–3298,3385–3402 uses fitted storage without that command. K 2283–2286 reports a firmware-dependent alias.
- **How it could be settled** — Use complementary rows 0 and 512 on 1002C, 3002C and 573. Vary texture, CLUT, fill, blit, DMA read/write and display independently on both sides of reset.
- **Current implementation choice** — No driver yet. Separate fitted rows from the enable latch. Start with the documented texture rule and qualify all other consumers independently.
