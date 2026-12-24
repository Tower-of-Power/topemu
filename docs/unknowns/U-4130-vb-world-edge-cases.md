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

**Question** — Negative or very large world sizes, the range of the overplane character and the values the chip writes into its work memory (world halfwords 11 to 15, affine halfwords 5 to 7) are not documented.

**Why it matters** — Effects outside the common cases.

**What the references say** — Sacred Tech Scroll, read in full on 2026-12-24 (doc-verified): flags these as open and states the rest. Mednafen 1.32.1 (`src/vb/vip_draw.inc:24-493`) differs from the documentation in places: it masks the low four bits of the parameter base, keeps group 0 instead of returning to group 3, applies the eye flags of an object world, and has no rule for more than 8 maps.

**How it could be settled** — A test program for each case.

**Current implementation choice** — The documentation wherever it states a rule. A world with zero or negative size draws nothing, and the work memory is left alone.
