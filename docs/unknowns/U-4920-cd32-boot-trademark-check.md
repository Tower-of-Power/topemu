---
system: cd32
component: "Boot from disc"
question: "Exactly which bytes of the trademark file does the extended ROM compare, and what does it do when they differ?"
impact: medium
impact_note: "whether project test discs boot on original firmware"
filed_from: "[CD32 research note](../research/cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4920 — Trademark check at boot

- **Question** — A bootable disc carries a trademark file directly after the volume descriptors. It is not known whether the ROM compares the whole file, a hash or a part of it, or what a mismatch does.
- **Why it matters** — Project test discs must boot without shipping a file that belongs to somebody else.
- **What the references say** — The developer documentation states that the file must be there and that a CDTV file selects the ECS mode (official); it does not describe the comparison.
- **How it could be settled** — Run the original firmware with a test disc whose file is changed one region at a time (after ticket R-9).
- **Current implementation choice** — None. Discs are not mounted yet.
