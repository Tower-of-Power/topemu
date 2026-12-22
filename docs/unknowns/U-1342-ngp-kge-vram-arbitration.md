---
system: ngp
component: "VRAM arbitration and fetch deadlines"
question: "What are the display fetch slots and VRAM contention rules?"
impact: high
impact_note: sprite dropout and raster updates
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1342 · VRAM arbitration and fetch deadlines

**Question.** When does the engine fetch sprite records, sprite palette selectors, map words and
pattern rows, and what happens to a line when CPU accesses exhaust its rendering time?

**Why it matters.** Sprite and tile edits during HINT or active display can land on different
lines. A busy bus can make a sprite disappear or draw partly.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
SNK describes double line buffering, VRAM arbitration and a character-over flag that clears at
the end of VBlank. It exempts registers and K2GE RGB palette RAM from the fetch conflict
(official [1], [2]). ares captures sprite geometry and palette selection at line start but reads
pattern pixels during output. It does not generate character over ([7], `kge/sprite.cpp:1–58`,
`kge/kge.cpp:40–77`). RACE sorts sprites at the start of the frame ([10], `graphics.c:625–640`).

**Current choice.** Start from the ares sprite snapshot and bus timing until fetch slots can be
measured. Keep the documented contention and C.OVR lifetime as hardware behavior.

**Experiment.** Phase-sweep writes to the three VRAM regions and the sprite palette selectors,
using alternating tiles and a dense overlapping sprite scene. Capture the first affected pixel,
CPU bus waits and C.OVR through frame rollover.
