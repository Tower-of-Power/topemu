---
system: dc
component: "Tile accelerator"
question: "Which parameters open a list, and what does an end of list do when none is open?"
impact: medium
impact_note: "a program that waits for the end of an empty list could hang"
filed_from: "[Tile accelerator input](../../crates/top-holly/src/ta.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5232 — Opening and closing tile accelerator lists

- **Question** — Does a user tile clip parameter open the list its control word names? Does an end of list without an open list raise an interrupt, and which one? Does `TA_LIST_INIT` or `TA_LIST_CONT` change the user tile clip?
- **Why it matters** — Programs wait for the end-of-list interrupt of every list they use, also of the empty ones. If the model does not raise an interrupt that the chip raises, the program hangs.
- **What the references say** — KallistiOS (<https://github.com/KallistiOS/KallistiOS>, `pvr_scene.c`) sends an empty polygon header before the end of a list without primitives (*homebrew*, medium). This suggests that an end of list alone does not count. The points about the clip have no source yet.
- **How it could be settled** — Read the tile accelerator chapter of the system architecture document; a test program on hardware that sends each case and reads the interrupt status.
- **Current implementation choice** — An end of list without an open list does nothing. The clip opens no list, and both registers leave it alone.
