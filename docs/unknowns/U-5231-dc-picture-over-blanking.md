---
system: dc
component: "Holly video output"
question: "Is the picture cut where blanking starts, or does it cover the blanking?"
impact: medium
impact_note: "some homebrew video modes lose lines or columns at the edge"
filed_from: "[Video output](../../crates/top-holly/src/vo.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5231 — Picture window over the blanking window

- **Question** — `VO_STARTX`, `VO_STARTY` and `FB_R_SIZE` can describe a picture that reaches into the blanking of `SPG_HBLANK` and `SPG_VBLANK`. Does the output show the picture there, or black?
- **Why it matters** — KallistiOS programs a VGA picture on lines 40 to 519 with blanking from line 516, and 768-pixel modes that end after the start of horizontal blanking. If blanking wins, four lines or 13 columns are missing.
- **What the references say** — Marcus Comstedt's notes (<https://mc.pp.se/dc/pvr.html>) describe the two registers as the range of the border colour, with black outside (*secondary*, medium), and do not mention the picture. The mode table is in `kernel/arch/dreamcast/hardware/video.c` of KallistiOS (<https://github.com/KallistiOS/KallistiOS>).
- **How it could be settled** — A test picture with numbered lines and columns in these modes, on a console with a monitor or capture device that shows overscan.
- **Current implementation choice** — The picture covers the blanking.
