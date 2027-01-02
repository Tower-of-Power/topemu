---
system: arcade
component: "ZN cabinet ports"
question: "What do the unused byte lanes of the cabinet ports, the addresses with no known use and the second byte of a digital report read?"
impact: low
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6006 — ZN cabinet port bits with no known source

- **Question** — What do the unused byte lanes of the cabinet ports, the addresses with no known use and the second byte of a digital report read?
- **Why it matters** — A program that reads a port as a word sees the lanes. A boot check that reads the whole report sees the second byte.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. Z 157–178 maps the ports over four bytes and names one. It leaves `1FA30000` and `1FA40000` without a function, and asks whether the first belongs to an interrupt. It gives ones at `1FB20000–07`. I 105–140 says that a digital report has one byte after the switches and never fills it in.
- **How it could be settled** — Read each port as a word with all inputs open and with all closed. Capture a whole digital report after an analog one and after power-on.
- **Current implementation choice** — The open lanes and the addresses without a function read ones. The second byte keeps what an earlier report left there, zero after power-on.
