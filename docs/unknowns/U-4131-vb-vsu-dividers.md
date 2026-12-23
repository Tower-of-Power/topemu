---
system: vb
component: "VSU"
question: "What are the envelope, sweep, modulation and noise rules as the documentation states them, and how is the output rate derived?"
impact: high
impact_note: "all sound"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4131 — VSU clocks, noise taps and phase rules

**Question** — The research session read the base clocks, the frequency rule, the restart on an SxINT write and the mixing arithmetic verbatim. The envelope, sweep, modulation and noise sections were seen only through a summary, and the derivation of the documented 41,700 Hz output rate was not read.

**Why it matters** — Pitch and timbre of every title.

**What the references say** — Sacred Tech Scroll, VSU section (doc-recalled for clocks; channel layout doc-verified).

**How it could be settled** — Re-read the section in the spec ticket; then a console recording for the phase rules.

**Current implementation choice** — The values in the `top-vsu` header, each marked as recalled.
