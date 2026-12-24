---
system: saturn
component: "VDP1 frame buffers"
question: "At which lines does VDP1 erase the displayed frame buffer and exchange the two buffers?"
impact: high
impact_note: "every frame of every program that draws"
filed_from: "[VDP1](../../crates/top-vdp1/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4811 — Lines of the VDP1 erase and frame buffer change

- **Question** — At which line and dot are the buffers exchanged in one-cycle and manual mode? How many lines does the erase in the field take, and which part of the rectangle is done when the V-blank erase runs out of time?
- **Why it matters** — Drawing starts at the change. An error of some lines changes how much is drawn in a frame, and an unfinished erase leaves old pixels on the screen.
- **What the references say** — The VDP1 manual (ST-013-R3, pp. 38 to 41) says that FCM and FCT take effect at the field change and forbids their access from the first to the second H-blank-in after V-blank-out. It gives no line for the change itself (official for the rules, unknown for the lines).
- **How it could be settled** — The reference emulator first (plan ticket R-03); then a console program that fills the buffers with different colours and records the first drawn line.
- **Current implementation choice** — The crate stores the requests and performs neither the erase nor the change yet.
