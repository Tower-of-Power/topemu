---
system: vb
component: "Display brightness"
question: "How do BRTA, BRTB, BRTC, REST and the column table become emitted light?"
impact: high
impact_note: "every picture"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4126 — Brightness registers to emitted light

**Question** — The unit of the brightness registers, the behaviour when the pulses exceed the column time, and the response of the LED are not settled from documentation read in this session.

**Why it matters** — Fades, flashes and the relative shade of every pixel.

**What the references say** — Sacred Tech Scroll, VIP display section: three pulse durations, level 3 is the sum, repeat from the column table (doc-recalled).

**How it could be settled** — Photodiode measurement on a console against register sweeps.

**Current implementation choice** — Light is the lit time summed over repeats, clamped to the column time, linear.
