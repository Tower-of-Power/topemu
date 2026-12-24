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
- **What the references say** — The VDP1 manual (ST-013-R3, pp. 38 to 41) says that FCM and FCT take effect at the field change and forbids their access from the first to the second H-blank-in after V-blank-out. It gives no line for the change itself. Page 49 gives 8 clocks per erased pixel and the clocks of a V-blank (raster clocks minus 200, times the blanked lines), and says that this is not enough for a whole screen (official for the rules, unknown for the line).
- **What the reference emulators do** — Both start the V-blank erase in the H-blank of its first line and carry out FCM and FCT in the H-blank of its last line. Both need 1 clock per 16-bit word and not 8; one adds 8 clocks per line. The second one had to lower the 200 clocks lost per line to 113, because titles showed unerased pixels. Both take the erase settings at the change (high for the lines, medium for the clocks).
- **How it could be settled** — A console program that fills the buffers with different colours, erases them in V-blank with areas of growing size and reads back how much was done.
- **Current implementation choice** — The lines and the 1 clock per word with 8 clocks per line. The board gives the number of clocks of the V-blank.
