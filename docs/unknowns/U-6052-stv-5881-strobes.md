---
system: arcade
component: "ST-V 315-5881 bus strobes and readiness"
question: "How many output words does each 315-5881 bus access consume, and what are the ready, reset and readback rules?"
impact: high
impact_note: "Stream alignment and transfer stalls"
filed_from: "[ST-V study](../research/stv/README.md) §6"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6052 — ST-V 315-5881 bus strobes and readiness

**Question.** How many output words does each 315-5881 bus access consume,
and what are the ready, reset and readback rules?

**Why it matters.** A second consumption on retry shifts all following data.
Master-only address handling in a reference cannot establish the physical
DMA path.

**Evidence** ([source key](../research/stv/README.md#references))

M 327–405 and P 157–221 (single-source) describe two successive results on a
long read, a control gate and retained ports. They leave partial reads,
unused lanes, other initiators and electrical wait timing unresolved.

**How to settle it.** Measure address, lane and ready strobes during
ordinary cartridge operation. Compare short and long requests, master and
DMA grants, repeated accesses and reset during a transfer. Record timing and
transaction counts only.

**Current choice.** No ST-V driver yet. Keep the long-read contract
provisional. Track width, grant and committed beats separately. Do not infer
a dummy read or present unresolved accesses as verified.
