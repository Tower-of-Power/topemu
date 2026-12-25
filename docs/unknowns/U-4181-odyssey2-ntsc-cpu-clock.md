---
system: odyssey2
component: "Console board"
question: "How does the NTSC board produce the 8048's 5.369 MHz input from the 7.159 MHz crystal, and are its edges evenly spaced?"
impact: medium
impact_note: "phase between processor cycles and video dots on NTSC"
filed_from: "[board specification](../../crates/top-odyssey2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4181 — NTSC processor clock derivation

- **Question** — How does the NTSC board produce the 8048's 5.369 MHz input from the 7.159 MHz crystal, and are its edges evenly spaced?
- **Why it matters** — A 3/4 ratio cannot come from a plain divider. If the board removes one pulse in four, oscillator periods are uneven and the position of a strobe inside a machine cycle moves by up to half a video clock from cycle to cycle.
- **What the references say** — the archived homebrew developer documentation (Gust) gives the input as the crystal divided by 4/3, 5.369318 MHz, and a forum post seen as an extract gives the same dividers and "exactly 10 pixels" per processor cycle (`single-source`). [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) describes a 1.79 MHz clock divided by 5, which is the same machine cycle seen after the 8048's internal ÷ 3. The circuit is not described. [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) also uses crystal × 3/4 and does not say how the board makes it.
- **How it could be settled** — The console's service manual schematic, or a logic-analyser capture of the 8048's clock input.
- **Current implementation choice** — Crystal × 3/4.
