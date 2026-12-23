---
system: intv
component: "AY-3-8914"
question: "How do the two envelope-select bits of the 6-bit level registers scale the envelope, which bits read back, what is the DAC curve, and how do the 8914, 8914A and 8917 differ?"
impact: medium
impact_note: "envelope sounds; volume balance"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4303 — AY-3-8914: ay 3 8914 level envelope and dac

- **Question** — How do the two envelope-select bits of the 6-bit level registers scale the envelope, which bits read back, what is the DAC curve, and how do the 8914, 8914A and 8917 differ?
- **Why it matters** — Envelope sounds; volume balance.
- **What the references say** — The Intellivision Wiki states the 6-bit register, that `$30`–`$3F` select the envelope and that a program may read back `$1F` after writing `$3F`. Community notes report that the settings `01` and `10` attenuate the envelope (single-source). The General Instrument data manual covers the AY-3-8910 register functions and a nominal logarithmic curve only.
- **How it could be settled** — Record each channel at all 64 level values with a running envelope on each chip variant; read back every register after writing all-ones.
- **Current implementation choice** — `00` fixed level; `11` envelope at full scale; `10` envelope shifted right by one; `01` shifted right by two. Read-back mask `$3F`. The DAC curve is the AY curve already in the sound chip crate (see U-1150). All three part numbers behave alike.
