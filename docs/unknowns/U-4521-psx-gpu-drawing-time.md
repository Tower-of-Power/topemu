---
system: psx
component: "graphics"
question: "How long does each drawing command take, and when exactly do the ready bits of the status register change?"
impact: high
impact_note: "programs that wait for the ready bits or for the end of a list"
filed_from: "[PlayStation research note](../research/psx/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4521 — Drawing time and ready bits

- **Question** — How long does each drawing command take, and when exactly do the ready bits of the status register change?
- **Why it matters** — Software paces itself on the ready bits and on the end of the DMA transfer. Too fast or too slow drawing changes the frame rate and can break synchronisation.
- **What the references say** — `psx-spx` calls the drawing time of polygons and of transfers unknown ("DMA Channels", "DMA Transfer Rates"; `doc (psx-spx)`).
- **How it could be settled** — Hardware tests that measure the ready bits with a timer for each primitive, size and texture mode.
- **Current implementation choice** — None yet: the graphics crate is not written.
