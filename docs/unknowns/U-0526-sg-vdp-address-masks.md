---
system: sg1000 / sc3000
component: "SG VDP address masks"
question: "How do nonstandard mode selections and Graphics II masks differ across Sega-fitted TI parts?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0526 · How do nonstandard mode selections and Graphics II masks differ across Sega-fitted TI parts?

**Why it matters.** Cleared mask bits can make patterns alias even when colours look correct.

**Evidence.** [Young](https://github.com/cbmeeks/TMS9918/blob/master/tms9918a.txt) §§3.3, 3.5–7 describes page masks and combined modes. [MAME](https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/video/tms9928a.cpp#L229-L235) models extra 99xx coupling between colour and pattern masks that is absent on 91xx (`single-source` each). [TI manual](https://peacockmedia.software/tms/TMS9918datasheet.pdf) §2.4.2 documents the standard arrangement (`official`).

**How to settle it.** Fill distinguishable name, pattern and colour pages, clear each address mask bit in turn, then exercise mixed mode selects and capture each visible third on a marked 9918A, 9929A and 9118.

**Current choice.** Use standard modes and full-size layout as conformance tests. Undocumented masks on a specific Sega board require labelled evidence. Stage 1 only. No implementation or hack introduced.
