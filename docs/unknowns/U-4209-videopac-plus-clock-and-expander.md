---
system: odyssey2
component: "Videopac+ clock and 8243"
question: "Which phases, pixel fetch deadlines and initial 8243 levels are observable on a G7400 or JO7400?"
impact: medium
impact_note: "raster changes, colour masks and the first frame"
filed_from: "[Videopac+ board specification](../../crates/top-odyssey2/src/plus.rs) (#2882)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4209 — Videopac+ clock phase, line fetch and expander readback

**Question.** How does the independent CPU clock align with video after
power-on, when do writes become visible, and what do previously unwritten
8243 ports supply to logical operations and reads?

**Why it matters.** A write during the line can change the next glyph or
wait until a later fetch. A first OR operation can hide different colours
depending on the initial latch. An expander read might see the port value.

**Evidence.** The [board references](../../crates/top-odyssey2/src/plus.rs)
1–3 are single-source (MAME). The machine configuration uses 5.911 MHz for
the CPU and 3.5468 or 3.5625 MHz for video. The reference samples a whole
line at its start and initializes both decoder masks high but the internal
8243 registers low. Its P2 read path samples the keyboard. Its notes and
the connected callbacks disagree about which mask each port controls.
The nominal PAL rate in the earlier research is for the G7000.

**How to settle it.** Compare both service schematics and record PROG, P2,
the pixel clocks, CX and RGB while a synthetic cartridge changes one mask
bit or one glyph at successive delays. Include cold reads, OR and AND on
each port before any direct write, and several power cycles.

**Current choice.** Use the reference configuration and connected outputs.
Both timelines start at zero, with the first half dot at tick zero. Latch
the EF line once, apply masks at the first pixel after each strobe, and
return an undriven low nibble on reads. The phase is deterministic.
