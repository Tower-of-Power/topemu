---
system: vb
component: "VIP drawing"
question: "Which frame-buffer pair is displayed first after reset, and when does the toggle happen?"
impact: medium
impact_note: "first frames after boot"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4129 — Frame buffer selection after reset

**Question** — The documentation asks for research on the toggle instant and the default pair.

**Why it matters** — The first pictures after power-on and software that draws directly into a frame buffer.

**What the references say** — Sacred Tech Scroll, VIP section (doc-recalled).

**How it could be settled** — Direct frame-buffer write test on a console.

**Current implementation choice** — Pair 0 displayed first; toggle at GAMESTART when drawing is enabled.
