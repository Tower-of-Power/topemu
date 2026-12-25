---
system: pippin
component: "PowerPC 603 core"
question: "Which PowerPC 603 revision is fitted to the Pippin consoles, and what does the processor version register read?"
impact: low
impact_note: "the ROM may branch on the revision"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5001 — PowerPC 603 revision on the consoles

- **Question** — Which PowerPC 603 revision is fitted to the Pippin consoles, and what does the processor version register read?
- **Why it matters** — The ROM may branch on the revision.
- **What the references say** — The 603 manuals give the version half as 0x0003. The revision half depends on the mask set of the part. The Open Firmware of a console gives the processor version `0x00030302` (<https://blitter.net/blog/2018/09/24/exploring-the-pippin-roms-part-5-open-firmware/>, read 2026-12-24; an @WORLD with ROM 1.2 by its context). The firmware fills this property from the register on other machines of the family, which is recalled and not checked here.
- **How it could be settled** — The same reading from an Atmark and a KMP 2000.
- **Current implementation choice** — `Cpu::new` takes the revision half as a parameter. `top-machine-pippin` passes `0x0302` for every model.
