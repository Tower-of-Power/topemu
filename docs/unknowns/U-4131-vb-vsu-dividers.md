---
system: vb
component: "VSU"
question: "What are the exact divider chains, the noise tap table and the phase reset rules?"
impact: high
impact_note: "all sound"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4131 — VSU clocks, noise taps and phase rules

**Question** — This research session did not re-read the VSU timing section, so the divider chains, the eight noise taps and the reset of phase on register writes are recorded from memory only.

**Why it matters** — Pitch and timbre of every title.

**What the references say** — Sacred Tech Scroll, VSU section (doc-recalled for clocks; channel layout doc-verified).

**How it could be settled** — Re-read the section in the spec ticket; then a console recording for the phase rules.

**Current implementation choice** — The values in the `top-vsu` header, each marked as recalled.
