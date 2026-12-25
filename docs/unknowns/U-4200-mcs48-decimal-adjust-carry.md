---
system: odyssey2
component: "Intel 8048 (MCS-48)"
question: "What is the carry after `DA A` when the low-digit correction carries out of the byte, and when carry was set on entry but the high digit does not overflow?"
impact: low
impact_note: "multi-byte decimal arithmetic, for example score counters"
filed_from: "[MCS-48 specification](../../crates/top-mcs48/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4200 — Carry after `DA A` in the cases the manual leaves open

- **Question** — What is the carry after `DA A` when the low-digit correction carries out of the byte, and when carry was set on entry but the high digit does not overflow?
- **Why it matters** — Score and timer displays use decimal arithmetic. A wrong carry corrupts the next digit pair.
- **What the references say** — The manual (1976 edition, p. 4-12, `official`) says: if bits 0–3 are above 9 or AC is set, add 6; then if bits 4–7 are above 9 or C is set, add 6 to them; C is set on overflow and cleared otherwise. Its example is `9B` giving `01` with carry. Read literally, an accumulator of `10` with carry set gives `70` with carry cleared, which would break decimal addition of more than two digits. The text also does not say whether a carry out of the first step (`FA`–`FF`) counts. [MAME's processor source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/cpu/mcs48/mcs48.cpp) has the same reading: CY is never cleared, and the first step sets it above `$F9`.
- **How it could be settled** — Run `DA A` over all 1,024 combinations of accumulator, C and AC on hardware, or read the instruction's flag column in a later Intel data sheet.
- **Current implementation choice** — Carry stays set when it was set on entry, and is set when either step carries. AC is not changed.
