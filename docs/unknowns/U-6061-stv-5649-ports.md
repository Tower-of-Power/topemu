---
system: arcade
component: "ST-V 315-5649 port decode and direction"
question: "Where does the I/O window repeat, how do output and direction reads resolve, and which ports receive coins 3 and 4?"
impact: high
impact_note: "Test menu, extra players and coin accounting"
filed_from: "[ST-V study](../research/stv/README.md) §5"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6061 — ST-V 315-5649 port decode and direction

**Question.** Where does the I/O window repeat, how do output and direction
reads resolve, and which ports receive coins 3 and 4?

**Why it matters.** An input driven as an output can hide a switch. A
duplicated signal on the fourth button line can also issue a false credit.

**Evidence** ([source key](../research/stv/README.md#references))

S pp. 3–5 (official) assigns individual coin contacts. M
129–173,1063–1073,1498–1554 and G 65–173 (single-source) suggest a +20
mirror and output latch reads. D 321–336 and I 368–409 (single-source) use a
wider decode, combine pin and latch values and expose direction.

**How to settle it.** Read each odd offset and possible mirror before and
after direction changes on unconnected test outputs. Check the physical
levels with a high-impedance probe. Pulse each coin contact independently in
common and individual modes and compare port transitions to meter edges.

**Current choice.** No ST-V driver yet. Start with G’s latch and M’s +20
mirror. Keep auxiliary contacts separate from action inputs until the
harness is established.
