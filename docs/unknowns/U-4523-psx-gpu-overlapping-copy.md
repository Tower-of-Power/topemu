---
system: psx
component: "graphics"
question: "In which order does a copy inside video memory read and write its pixels, and what is the result when the two areas overlap?"
impact: low
impact_note: "titles that scroll a picture with an overlapping copy"
filed_from: "[graphics specification](../../crates/top-psx-gpu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4523 — Overlapping copy inside video memory

- **Question** — In which order does a copy inside video memory read and write its pixels, and what is the result when the two areas overlap?
- **Why it matters** — With an overlap, the order decides which pixels are read after they were already replaced. The chip may also read a run of pixels before it writes them.
- **What the references say** — The community hardware specification describes the masking of the parameters and the wrap at the edges. It says nothing about the order (`doc (psx-spx)`).
- **How it could be settled** — A hardware test that copies a numbered pattern by one to forty pixels in each direction, and reads the result back.
- **Current implementation choice** — One pixel at a time, left to right and top to bottom. Each pixel is read right before it is written.
