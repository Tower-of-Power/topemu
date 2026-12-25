---
system: vb
component: "VIP drawing"
question: "How does the time of the drawing pass depend on the worlds it draws?"
impact: high
impact_note: "games that poll XPSTTS or rely on OVERTIME"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4127 — Duration of the drawing pass

**Question** — An empty picture takes about 2.8 ms; the cost of normal, H-bias, affine and object worlds is not documented.

**Why it matters** — Software that polls XPSTTS, or that draws more than fits in a game frame and meets OVERTIME.

**What the references say** — Sacred Tech Scroll, read in full on 2026-12-24 (doc-verified): only the empty case, and that affine worlds are expensive. Mednafen 1.32.1 (`src/vb/vip.cpp:1330-1388`): a constant 4,480 clocks for each block of 8 rows, 6.3 ms for a picture (single-source).

**How it could be settled** — A test program that times XPEND against the timer for each kind of world.

**Current implementation choice** — The constant of the reference, `top_vip::BLOCK_CLOCKS`. OVERTIME cannot happen with it.
