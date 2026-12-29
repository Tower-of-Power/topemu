---
system: arcade
component: "Capcom ZN sound interrupt"
question: "What generates periodic Z80 INT and what happens to a second command before port zero is read?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6002 — Capcom ZN sound interrupt

- **Question** — What generates periodic Z80 INT and what happens to a second command before port zero is read?
- **Why it matters** — Simultaneous NMI, interrupt acknowledge and submission can lose commands.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. Z 590–663 models a pending byte and cites a CPS-2 measurement for 250 Hz. Q 10–31 describes the separate DSP handshake.
- **How it could be settled** — Time INT against the 8 MHz clock and vary two command writes around an input instruction. Record NMI transitions and the byte received in a synthetic program.
- **Current implementation choice** — No driver yet. Compare with a one-byte latch, NMI on pending and independent held 250 Hz INT. Verify overrun before assigning a queue depth beyond one.
