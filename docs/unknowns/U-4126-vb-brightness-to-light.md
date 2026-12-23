---
system: vb
component: "Display brightness"
question: "What happens when the brightness pulses do not fit the column time, and how does the LED respond?"
impact: high
impact_note: "every picture"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4126 — Brightness registers to emitted light

**Question** — The behaviour when the pulses exceed the column time, and the response of the LED, are not settled. The units are: the documentation gives 5 ns per count of the brightness registers and 200 ns per count of the column length.

**Why it matters** — Fades, flashes and the relative shade of every pixel.

**What the references say** — Sacred Tech Scroll, VIP display section: three pulse durations, level 3 is the sum, repeat from the column table (doc-recalled). Units of 5 ns for BRTA, BRTB, BRTC and REST, and the column table entry format, were read verbatim (doc-verified).

**How it could be settled** — Photodiode measurement on a console against register sweeps.

**Current implementation choice** — Light is the lit time summed over repeats, linear, with no clamp (`top_vip::light`).
