---
system: arcade
component: "ST-V Matrix, movement and trigger sampling"
question: "When do panel rows, movement counters, analog samples and beam or strike inputs latch and clear?"
impact: medium
impact_note: "Mahjong, bowling, rotary and hammer controls"
filed_from: "[ST-V study](../research/stv/README.md) §5"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6062 — ST-V Matrix, movement and trigger sampling

**Question.** When do panel rows, movement counters, analog samples and beam
or strike inputs latch and clear?

**Why it matters.** A counter read split across motion can tear. A strike
code and a beam position also require different timestamps.

**Evidence** ([source key](../research/stv/README.md#references))

S pp. 2,5 (official) lists connectors and panel types. M
188–194,231–317,1636–1659,1952–1978 and G 84–90,122–127,148 (single-source)
suggest active-low rows, sequential counters and ADC, but differ on counter
reset. I 94–133 corroborates encoded hammer positions. A trigger connector
alone establishes no beam timing.

**How to settle it.** Select two known matrix contacts and vary row settling
time. Step a quadrature source between high and low reads, toggle reset and
change ADC input mid-scan. Compare a timed trigger with VDP2 latch status
and a hammer strike with A/B/C transitions on their respective panels.

**Current choice.** No ST-V driver yet. Model each fitted panel separately.
Start with active-low rows and sequential G reads. Keep ADC, relative axes,
beam edges and encoded hammer positions distinct.
