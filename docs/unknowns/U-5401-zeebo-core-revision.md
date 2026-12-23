---
system: zeebo
component: "Application processor"
question: "Which revision of the ARM1136 core is in the MSM7201A (r0, ARMv6, or r1, with the ARMv6K additions), and is it the variant without VFP?"
impact: medium
impact_note: "selects the decode table level and the identification register value"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5401 — Application processor: core revision

- **Question** — Which revision of the ARM1136 core is in the MSM7201A (r0, ARMv6, or r1, with the ARMv6K additions), and is it the variant without VFP?
- **Why it matters** — Selects the decode table level and the identification register value.
- **What the references say** — The developer guide says ARM11 at 528 MHz and that floating point is not hardware accelerated. The exact part name is recalled as ARM1136EJ-S. No source read gives the revision.
- **How it could be settled** — A probe applet (or a statement in Qualcomm's public chipset documentation) reporting the main identification register.
- **Current implementation choice** — ARMv6 without the K additions and without VFP; the K instructions decode as undefined behind a profile switch.
