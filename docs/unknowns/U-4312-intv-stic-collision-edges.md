---
system: intv
component: "STIC collisions"
question: "At the edges of the displayed area, which pixels of an object count for each kind of collision?"
impact: medium
impact_note: "programs that detect screen exits by the border bit"
filed_from: "[STIC](../../crates/top-stic/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4312 — STIC: collisions at the edges of the displayed area

- **Question** — At the edges of the displayed area, which pixels of an object count for each kind of collision?
- **Why it matters** — Programs that detect screen exits by the border bit.
- **What the references say** — The notes that ship with the reference emulator describe a border one pixel wide, one scan line tall above and below, that counts for border and object collisions; background collisions reach one column further than the displayed area on the right and exclude the bottom edge (single-source). They do not say whether the last visible scan line counts as the bottom edge; the emulator's code stops one line before it.
- **How it could be settled** — Move a one-pixel object over each edge on a console, over set background pixels and over a second object, and read the collision registers every frame.
- **Current implementation choice** — The notes, with background collisions on every visible scan line.
