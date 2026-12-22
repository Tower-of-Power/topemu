---
system: ngp
component: "HBlank pin timing"
question: "At what clocks do both HBlank pin edges occur, including the terminal pulse?"
impact: high
impact_note: "timer 0 and micro-DMA"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1337 · HBlank pin timing

**Question.** Where do both TI0 transitions fall relative to the raster counters on visible
lines and terminal line, and how does `$8000[6]` affect a pulse already in flight?

**Why it matters.** Timer 0 and HINT-triggered micro-DMA depend on which transition arrives and
how much time remains before drawing.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
SNK identifies lines 0–150 and 198 at reset, with HINT labels at their beginnings and a separate
end-of-line software access interval (official [1], [2]). ares takes /HBLANK low at clock 480 on
lines 0–150 and at clock 0 of the terminal line, then high at line end ([7],
`kge/kge.cpp:40–77`). MAME asserts its callback at line start and releases at 480 ([8],
`k1ge.cpp:368–421`). Mednafen raises its event at line end ([9], `gfx.cpp:109–120`,
`interrupt.cpp:236–248`).

**Current choice.** Use the documented pulse count and the ares waveform as the single-source
phase model. TI0 counts rising edges when selected by timer 0. Keep live enable behavior open.

**Experiment.** Capture TI0, LCD line timing and CPU write strobes around lines 149–153 and
197–0. Toggle the enable before and after each observed transition.
