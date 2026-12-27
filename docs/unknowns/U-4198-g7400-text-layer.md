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
- **What the references say** — Public descriptions say the pair draws a character layer behind the 8245 picture and that a per-colour mask lets it show through (`corroborated`). The select line (port 1 bit 5) is `inferred`. The Thomson data sheet covers the chips (`official`, not yet read); 40 by 25 cells of 8 by 10 pixels is the family figure and `unverified` for this pair. [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) selects the pair with port 1 bit 5 low, A2 as read/write, and sets two transparency masks through an I/O expander on port 2; it lists the matrix of the added keys and the extra RAM addressing.
- **How it could be settled** — Reading the data sheet and the G7400 service manual; then a test cartridge on the reference emulator.
- **Current implementation choice** — The [board](../../crates/top-odyssey2/src/plus.rs) follows the pinned driver (`single-source`). P1.5 selects the mailbox, A2 sets direction and A1..0 choose the register. The connected outputs assign P4/P5 to EF colour and P6/P7 to 8245 priority. The pair draws 40 columns and up to 25 rows, including the service row. Two additional keyboard rows hold twelve keys. [U-4209](U-4209-videopac-plus-clock-and-expander.md) tracks phase, fetch timing and initial 8243 levels.
