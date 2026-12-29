---
system: arcade
component: "System 573 expansion lanes"
question: "How do byte writes, empty banks and a bank change between bus cycles affect System 573 DEV0?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6030 — System 573 expansion lanes

- **Question** — How do byte writes, empty banks and a bank change between bus cycles affect System 573 DEV0?
- **Why it matters** — A split store can reach a different flash chip or inadvertently change cartridge pins.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. K 63–70,121–125,633–655 reports tied card selects and unspecified narrow writes. D 983–992,1140–1149 maps halfword banks.
- **How it could be settled** — With a read-only card test fixture, capture lane selects and bank lines for all widths. Compare reserved banks after known driven values and across reset.
- **Current implementation choice** — No driver yet. Model documented wide accesses and distinct card selects. Do not assume byte programming or wrap reserved banks.
