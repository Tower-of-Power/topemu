---
system: vb
component: "VIP worlds"
question: "How are unusual world sizes, parallax values and overplane characters treated?"
impact: medium
impact_note: "effects outside the common cases"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4130 — World attribute edge cases

**Question** — Widths and heights beyond the picture, large parallax and the range of the overplane character are flagged as needing research.

**Why it matters** — Scaling and scrolling effects at the picture edges.

**What the references say** — Sacred Tech Scroll, world section (doc-recalled).

**How it could be settled** — Synthetic scenes compared with a console capture.

**Current implementation choice** — Follow the reference emulator.
