---
system: odyssey2
component: "Intel 8244 / 8245"
question: "When two characters or quads overlap in the same lines, what exactly is drawn, and when is status bit 7 set and cleared?"
impact: medium
impact_note: "the garbage drawn when characters share lines"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4187 — Picture produced by overlapping characters and quads

- **Question** — When two characters or quads overlap in the same lines, what exactly is drawn, and when is status bit 7 set and cleared?
- **Why it matters** — Programs avoid the case, so most of the library is safe; a few rely on the status bit or show the corruption briefly.
- **What the references say** — the archived homebrew developer documentation (Gust) says overlapping characters corrupt each other because the chip has one character ROM address path, and that status bit 7 reports it (`single-source`). The resulting pixels are not described.
- **How it could be settled** — A test program with two characters approaching each other one pixel per frame, photographed on hardware, and a read of the status register each frame.
- **Current implementation choice** — `top-i8244` keeps the status bit clear and draws nothing yet. The picture tickets follow the reference emulator.
