---
system: ngp
component: "Port reset and spare I/O"
question: "Which port latches, unmapped reads and power-control bits differ on the integrated part?"
impact: medium
impact_note: startup and power sequencing
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1317 · Port reset and spare I/O

**Question.** Which port latches, unmapped reads and power-control bits differ on the
integrated part?

**Why it matters.** Medium — startup and power sequencing.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
Official [1] pp. 32–36 and 175–177 disagree in prose and tables. [2] and [3] differ
on PA and alternate functions. [4] FF2378–2390 writes the muxes and FF1123, FF1859
use $B4. No reference identifies every bit of $B4–B7.

**How it could be settled.** Compare cold and warm reset bus traces up to first
firmware writes. Read reserved slots after two opposite bus patterns and correlate
$B4–B7 writes with rail and clock transitions.

**Current implementation choice.** Spec only. Use the register figures for defined
latches, single-source (ares) [2] zero for holes and byte storage for $B4–B7. Do not
equate firmware setup with reset.
