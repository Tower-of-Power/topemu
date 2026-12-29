---
system: arcade
component: "ST-V Settings, counters and game records"
question: "Which edits survive in the serial part, battery-backed RAM and RTC across Exit, clear operations, reset and cartridge replacement?"
impact: high
impact_note: "Save attachment and operator data"
filed_from: "[ST-V study](../research/stv/README.md) §4"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6043 — ST-V Settings, counters and game records

**Question.** Which edits survive in the serial part, battery-backed RAM and
RTC across Exit, clear operations, reset and cartridge replacement?

**Why it matters.** Saving only the serial cells could silently lose
bookkeeping or scores. A change of cabinet type can also clear counters by
design.

**Evidence** ([source key](../research/stv/README.md#references))

S pp. 7,12–13,18–20 (official) specifies operator effects. I 213–245,300–334
(single-source) associates cabinet fields with serial words. D
1369–1377,1592–1602,1867–1892,1967–1981 persists backup separately. M
444–447 (single-source) also models backup. Neither locates every game
record.

**How to settle it.** Use a disposable test cabinet image. Change one field
or credit, compare power-off before and after Exit, then repeat for a score,
the two clear scopes and a cold cart swap. Record write ranges, dates and
digests only.

**Current choice.** No ST-V driver yet. Maintain separate cabinet EEPROM,
backup and clock state. Let firmware format and clear cells. Assign no
universal score location.
