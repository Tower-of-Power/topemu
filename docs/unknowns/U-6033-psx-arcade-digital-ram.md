---
system: arcade
component: "GX894 DRAM decode"
question: "What drives digital board reads from 01800000 through 01FFFFFF and which mirrored ports prefetch?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6033 — GX894 DRAM decode

- **Question** — What drives digital board reads from 01800000 through 01FFFFFF and which mirrored ports prefetch?
- **Why it matters** — Address wrap and inadvertent prefetch can shift a stream by one word.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. K 1061–1074,3837–3840 identifies three 8 MiB parts and possible mirrors. J 130–133,308–342 models a 25-bit offset and larger backing.
- **How it could be settled** — Write distinct synthetic markers below each fitted boundary. Compare the next read after probing the gap and each port alias, with DRAM row strobes captured.
- **Current implementation choice** — No driver yet. Use 24 MiB populated storage. Keep the remaining select and mirror side effects separate from ordinary data-port reads.
