---
system: arcade
component: "ST-V Socket aliases and A-bus wait cycles"
question: "Which IC13 and IC7 socket views actually repeat, and do fitted boards extend the SCU wait settings?"
impact: high
impact_note: "Header recognition and DMA duration"
filed_from: "[ST-V study](../research/stv/README.md) §3"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6051 — ST-V Socket aliases and A-bus wait cycles

**Question.** Which IC13 and IC7 socket views actually repeat, and do fitted
boards extend the SCU wait settings?

**Why it matters.** A packed copy and an odd-lane repeat give different
memory-test results. Burst timing also determines when a second master can
use the bus.

**Evidence** ([source key](../research/stv/README.md#references))

M 55–79,2284–2296 and L 63–78 (one source family) populate two packed
aliases on Die Hard Arcade. B 794–807 and C 130–223 (single-source) do not
describe the same copies. T’s A-bus cost model has no socket measurements.

**How to settle it.** Compare byte and aligned reads at offsets 0, 100000,
200000 and 300000 on identified cart revisions. Record socket enables,
address pins and wait duration for uncached reads and SCU bursts under two
ASR0 settings. Cross into CS1 separately.

**Current choice.** No ST-V driver yet. Use packed aliases only on the
documented population and begin with the shared 16-bit SCU cost model.
