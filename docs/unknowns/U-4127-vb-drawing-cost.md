---
system: vb
component: "VIP drawing"
question: "How long does the drawing pass take for each kind of world?"
impact: high
impact_note: "games that poll XPSTTS or rely on OVERTIME"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4127 — Duration of the drawing pass

**Question** — An empty frame takes about 2.8 ms; the cost of normal, H-bias, affine and object worlds is not documented.

**Why it matters** — Frame pacing in software that waits for XPEND, and the OVERTIME / TIMEERR path.

**What the references say** — Sacred Tech Scroll, VIP drawing section: research needed for affine cost (doc-recalled).

**How it could be settled** — Measure XPEND time on a console for synthetic scenes; meanwhile adopt the reference emulator's model.

**Current implementation choice** — The reference emulator's model, to be written into the `top-vip` header by the spec ticket; the skeleton leaves the cost function explicit and unimplemented.
