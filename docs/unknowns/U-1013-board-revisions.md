---
system: tdo
component: "Anvil and discrete board identification"
question: "What ASIC revisions and region straps accompany each retail firmware identity, especially late FZ-10 and GDO-101P?"
impact: high
impact_note: "required for reliable Auto profile selection and correct revision-specific register and encoder behavior"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1013 — Anvil and discrete board identification

- **Question** — What ASIC revisions and region straps accompany each retail firmware identity, especially late FZ-10 and GDO-101P?
- **Why it matters** — Required for reliable Auto profile selection and correct revision-specific register and encoder behavior.
- **What the references say** — The FZ-10E service manual describes Anvil (official). The period headers declare Anvil-specific encoder, SlowBus, audio and CD DMA fields. Public catalogues disagree on whether the shared GoldStar digest came from GDO-101M or GDO-101P, and a TRY survey reports a distinct MADAM ID (single-source). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Collect case and board serial labels, ASIC and oscillator markings, strap readings and firmware hash/length. Record first reads of CLIO and MADAM revision registers and Anvil-specific register readback.
- **Current implementation choice** — The board module is a documentation stub. Keep unknown board/firmware pairings unresolved in the profile table. Apply documented fields only to positively identified hardware.
