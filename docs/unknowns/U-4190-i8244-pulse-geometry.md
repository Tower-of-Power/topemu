---
system: odyssey2
component: "Intel 8244 / 8245"
question: "At which horizontal counter values do horizontal blank and the T1 line rise and fall, on which line and dot does the vertical blank interrupt assert, how long is it, and what releases the interrupt output?"
impact: high
impact_note: "line counting through T1, the line interrupt, and the first cycle of every vertical blank handler"
filed_from: "[8244/8245 specification](../../crates/top-i8244/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4190 — Geometry of the blanking and interrupt pulses

- **Question** — At which horizontal counter values do horizontal blank and the T1 line rise and fall, on which line and dot does the vertical blank interrupt assert, how long is it, and what releases the interrupt output?
- **Why it matters** — The processor counts lines on the falling edge of T1 and the firmware starts its frame work from the interrupt. A machine cycle is 10 dots (NTSC), so an error of a few dots moves an event to another cycle.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998): horizontal blank lasts about 12 µs (about 43 clocks), status b3 goes to 1 for 40 µs at the start of vertical blank, and the counter increments at the end of each horizontal blank. the archived homebrew developer documentation (Gust): T1 pulses once per line and stays high from vertical sync through vertical blank; the interrupt is shared by vertical blank, the sound event and the optional line interrupt, and the documented handler tests them in that order. [2024 measurements](https://dansdigitalarchaeology.blogspot.com/2024/04/odyssey-2-xy-position-registers.html) (Boris): the line counter advances when the horizontal counter goes from `$CE` to `$CF`. None gives the blanking window in counter values or the release rule. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) gives the half dots of both blanking pulses (note 4 of the crate header) and never raises an interrupt at horizontal blank; [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) notes that tests on an 8244 found none and that the 8245 is open.
- **How it could be settled** — The Intel data sheet; a logic-analyser capture of T1, the interrupt pin and the address strobe on a console.
- **Current implementation choice** — The reference's pulses; no line interrupt on either part.
