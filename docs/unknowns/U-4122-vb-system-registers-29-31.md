---
system: vb
component: "V810 system registers"
question: "What do system registers 29, 30 and 31 do on this processor?"
impact: low
impact_note: "diagnostic only"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4122 — System registers 29 to 31

**Question** — The documentation lists the three registers by number without a meaning.

**Why it matters** — No retail dependency is known.

**What the references say** — Sacred Tech Scroll, CPU section (doc-verified): unknown significance.

**How it could be settled** — Read and write probes on a console.

**Current implementation choice** — The stock profile's behaviour in `top-v810`.
