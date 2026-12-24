---
system: vb
component: "V810 system registers"
question: "What are system registers 29, 30 and 31 for, and does any software use them?"
impact: low
impact_note: "diagnostic only"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4122 — System registers 29 to 31

**Question** — The documentation gives what each register does when it is read and written, and calls the meaning of 29 and 30 unknown.

**Why it matters** — No retail dependency is known.

**What the references say** — Sacred Tech Scroll, CPU section (doc-verified): register 29 holds 32 bits that can be read and written, 30 is read-only and always 4, and 31 returns the absolute value of the last word written to it.

**How it could be settled** — Read and write probes on a console.

**Current implementation choice** — The console profile of `top-v810` does what the documentation says for all three. A reset clears 29 and 31, whose values at reset are not documented. They are not in the processor layout shared with the PC-FX; the Virtual Boy machine has to save them in a layout of its own.
