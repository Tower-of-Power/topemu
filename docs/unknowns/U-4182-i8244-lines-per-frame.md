---
system: odyssey2
component: "Intel 8244 / 8245"
question: "How many lines per frame do the 8244 and the 8245 draw exactly, is the count the same every frame, and why does the beam Y register reach `$F7` when 240 lines are active?"
impact: high
impact_note: "frame length, every per-frame cycle count and mid-screen effects keyed to the Y register"
filed_from: "[8244/8245 specification](../../crates/top-i8244/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4182 — Lines per frame and range of the beam Y register

- **Question** — How many lines per frame do the 8244 and the 8245 draw exactly, is the count the same every frame, and why does the beam Y register reach `$F7` when 240 lines are active?
- **Why it matters** — The frame length fixes how many machine cycles a program has per frame (5,973.6 or 7,904 by the nominal figures) and titles that change registers mid-screen compare against the Y register.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) gives 262 lines, 22 of them vertical blank, as approximate figures. the archived homebrew developer documentation (Gust) gives 262 and 22 for NTSC and 312 and 72 for PAL (`single-source`), which leaves 240 active lines on both. [2024 measurements](https://dansdigitalarchaeology.blogspot.com/2024/04/odyssey-2-xy-position-registers.html) (Boris) found on hardware that Y is 0 at the end of vertical blank, counts up and holds `$F7` through vertical blank, which implies about 248 counted lines. A third party cites a frame rate that corresponds to about 262.4 lines (`unverified`). The Intel data sheet was not obtained.
- **How it could be settled** — The Intel 8244/8245 data sheet; a capture of the composite output with a logic analyser; a test program that logs Y against the processor's cycle counter over several frames.
- **Current implementation choice** — `top-i8244` uses 262/22 and 312/72, counts lines from the end of vertical blank and returns `min(line, $F7)` for Y, so Y stops at `$EF` in practice.
