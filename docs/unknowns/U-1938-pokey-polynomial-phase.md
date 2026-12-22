---
system: a5200 / a7800
component: "POKEY Polynomial phase"
question: "What state survives a live width switch or short INIT?"
impact: medium
impact_note: "noise phase and RANDOM readback"
---
# U-1938 — POKEY polynomial phase at width switches and INIT edges

**Question** — What happens to the shared noise path during immediate
9/17-bit switches and short INIT pulses, and what taps reach the four
audio latches while INIT is asserted?

**Why it matters** — RANDOM feeds cycle probes and timing-dependent software.
Fast noise can produce a constant or repeatable pattern at particular phases.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
pp.111–112 describes a bypassable eight-stage section, gradual clearing
and settled INIT audio taps of 0, 1, 0, 0. Figure-level phase for live
width switching is absent. Altirra 4.40
`src/ATAudio/source/pokey.cpp:2466–2495,2853–2887`,
`src/ATAudio/source/pokeytables.cpp:24–75` and
`src/ATAudio/source/pokeyrenderer.cpp:598–623,730–745` instead uses
parallel long phases, re-seeds on INIT exit and supplies ones to the
renderer in INIT. MAME 83e7f7b5
`src/devices/sound/pokey.cpp:633–641,1208–1220,1355–1404` also tracks
parallel long streams but shares audio sampling phase across channels
(single-source behaviors; poly9 read sequence reported from hardware).

**How it could be settled** — Alternate widths at several known phases and
read consecutive RANDOM values. Sample fast independent audio channels on
either side of a short INIT pulse to cross-check the four tap phases.

**Current implementation choice** — Follow Altirra's parallel long
streams, staged RANDOM forcing and phased noise taps, including renderer
polarity in INIT and re-seeding on its exit.
