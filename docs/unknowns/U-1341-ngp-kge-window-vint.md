---
system: ngp
component: "Window sampling and VINT"
question: "When do window bounds latch and how do they affect shortened-window VINT?"
impact: high
impact_note: window raster effects and interrupts
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1341 · Window sampling and VINT

**Question.** Do window origin and size take effect per line or per frame on each chip? Where do
VINT and status BLNK change when the vertical window is shortened, empty, outside the panel or
extends beyond coordinate 256?

**Why it matters.** Split-window raster effects and the interrupt schedule depend on whether the
draw limits and VINT use the same latched values.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
The K1GE manual says next frame. The SNK register sheet marks all four window registers
H-latched. Both graphics manuals describe VINT at `WBA.V + WSI.V`, or
at `WBA.V` for zero height. K2GE warns about over-limit sums (official [1], [2], [4]). MAME samples the window on line 0, Mednafen at HINT,
and ares per pixel. All three use a fixed line 152 vertical event ([7], `kge/kge.cpp:40–77`,
`kge/window.cpp:1–8`, [8], `k1ge.cpp:374–421`, [9], `gfx.cpp:79–120,158–176`). RACE also fixes
its blanking edges ([10], `graphics.c:730–746`).

**Current choice.** Use the register sheet's horizontal window latch and ordinary rectangle
clipping. Start VBlank, assert BLNK and deliver enabled VINT on entry to line 152
for every window size. Measure the manuals' window-extent claim and whether BLNK follows VINT.

**Implemented (#333).** The four window bounds are sampled with the other line latches. Sums above
256 are not wrapped or clamped below the panel edge. A zero dimension leaves only the fill.

**Experiment.** Change each bound during active output and blanking while recording LCD output,
INT4 and repeated reads of `$8010`. Include height zero and sums of 255, 256 and 257.
