---
system: vb
component: "VIP drawing"
question: "How long does SBOUT stay set?"
impact: low
impact_note: "software sampling SBOUT"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4128 — SBOUT pulse length

**Question** — The manufacturer's text gives 56 µs and a measurement gives up to 120 µs.

**Why it matters** — Rare polling of SBOUT.

**What the references say** — Sacred Tech Scroll, XPSTTS notes (doc-verified). Mednafen 1.32.1 (`src/vb/vip.cpp:1376`): 1,120 clocks, which is 56 µs (single-source). The two agree on the manufacturer's figure; the longer measurement stays unexplained.

**How it could be settled** — Console measurement with a polling loop.

**Current implementation choice** — 56 µs (1,120 processor clocks).
