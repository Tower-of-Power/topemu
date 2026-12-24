---
system: cd32
component: "Free replacement firmware"
question: "Can the AROS m68k ROM boot CD32 discs?"
impact: low
impact_note: "whether the console can start without the original firmware"
filed_from: "[CD32 research note](../research/cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4950 — AROS as CD32 firmware

- **Question** — The original firmware is copyrighted. A free replacement needs a working CD device, Akiko support and the console libraries; it is not confirmed that AROS has them for this machine.
- **Why it matters** — It decides whether the desktop may offer a free alternative.
- **What the references say** — Emulator documentation calls the compatibility of AROS low to fair and does not mention the CD32; one mailing-list message claims drive support (secondary).
- **How it could be settled** — Read the AROS documentation and source for the parts it provides, then try it when the machine boots original firmware (ticket R-9).
- **Current implementation choice** — Plan decision D7: the original firmware is required.
