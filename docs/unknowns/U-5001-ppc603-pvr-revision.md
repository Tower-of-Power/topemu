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
- **What the references say** — The 603 manuals give the version half as 0x0003. The revision half depends on the mask set of the part, and no document read so far names the part revision on the console boards.
- **How it could be settled** — A photograph of the processor marking on each board revision matched against the manufacturer part list, or the value a reference emulator reports with its source for it.
- **Current implementation choice** — `Cpu::new` takes the revision half as a parameter. `top-machine-pippin` passes 1, without a source for the part on these boards.
