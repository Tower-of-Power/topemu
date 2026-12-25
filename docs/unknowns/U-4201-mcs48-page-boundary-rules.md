---
system: odyssey2
component: "Intel 8048 (MCS-48)"
question: "Which page do a conditional jump with its operand in the last byte of a page, `JMPP @A` at location 255, and `MOVP3 A,@A` executed from the upper memory bank use?"
impact: medium
impact_note: "jump tables and table reads at page ends"
filed_from: "[MCS-48 specification](../../crates/top-mcs48/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4201 — Page used at page ends and by `MOVP3` in the upper bank

- **Question** — Which page do a conditional jump with its operand in the last byte of a page, `JMPP @A` at location 255, and `MOVP3 A,@A` executed from the upper memory bank use?
- **Why it matters** — Firmware and cartridges place tables and jump tables in fixed pages. A wrong page sends a jump 256 bytes away.
- **What the references say** — The manual states only two cases (`official`): a `DJNZ` that begins at location 255 of a page must jump to a target in the following page (p. 4-14), and `MOVP A,@A` at location 255 reads the following page (p. 4-23). For `MOVP3` it says PC bits 10–8 are set to 011 and does not mention bit 11. Nothing is said about an instruction that begins at location 254, about `JMPP`, or about the other conditional jumps (`inferred` for all three). [MAME's processor source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/cpu/mcs48/mcs48.cpp) takes the page of a jump from the operand's address, the page of `MOVP` and `JMPP` from the next instruction, and page 3 of the lower bank for `MOVP3`.
- **How it could be settled** — Test programs placed at page ends, on hardware or against two reference emulators.
- **Current implementation choice** — The same as the reference.
