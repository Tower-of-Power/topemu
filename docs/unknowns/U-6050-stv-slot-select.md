---
system: arcade
component: "ST-V Slot select and changeover"
question: "How are undriven PDR1 pins biased and when does a slot change affect pending bus transfers and empty positions?"
impact: high
impact_note: "Four-position selection and boot probes"
filed_from: "[ST-V study](../research/stv/README.md) §3"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6050 — ST-V Slot select and changeover

**Question.** How are undriven PDR1 pins biased and when does a slot change
affect pending bus transfers and empty positions?

**Why it matters.** Early firmware checks for a header. A vacant position
returning the wrong level can look like installed hardware.

**Evidence** ([source key](../research/stv/README.md#references))

S pp. 6,8,12–13 (official) describes installation and selection. L 6–16
(single-source) identifies a compatible subset. M 1138–1169,1395–1447 uses
bits 1–0 and zero for a vacant position. I 486–500 (single-source) differs
on idle levels and does not establish four-slot timing.

**How to settle it.** Cold-install two distinguishable diagnostic carts and
leave intervening positions vacant. Observe slot enables and PDR1 through
reset and direction changes. Move the select write across successive DMA
grants and compare the first changed word and any wait cycles.

**Current choice.** No ST-V driver yet. Use M’s binary order and provisional
vacant zero, distinct from erased FF. Keep the granted access bound to its
selected device pending measurement.
