---
system: pippin
component: "PowerPC 603 core"
question: "Is there a public per-instruction test vector set for the 32-bit PowerPC user and supervisor instruction sets?"
impact: medium
impact_note: "test plan of the core"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5002 — Instruction test vectors for PowerPC

- **Question** — Is there a public per-instruction test vector set for the 32-bit PowerPC user and supervisor instruction sets?
- **Why it matters** — Test plan of the core.
- **What the references say** — No single-step vector corpus for PowerPC is known to the author. Hardware test programs exist for later PowerPC consoles with a different processor.
- **How it could be settled** — Research ticket R-TESTS: survey with licences; otherwise write vectors from the manual and cross-check against a reference emulator used as a black box.
- **Current implementation choice** — No tests exist. The crate is a skeleton that has never been compiled.
