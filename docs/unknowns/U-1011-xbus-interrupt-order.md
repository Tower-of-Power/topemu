---
system: tdo
component: "XBUS, media and DMA interrupt ordering"
question: "What is the observable order of poll bits, media-change latches, transfer completion and primary/secondary FIQ for overlapping XBUS events?"
impact: medium
impact_note: the firmware driver can acknowledge one cause while a second becomes pending
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1011 — XBUS, media and DMA interrupt ordering

- **Question** — What is the observable order of poll bits, media-change latches, transfer completion and primary/secondary FIQ for overlapping XBUS events?
- **Why it matters** — The firmware driver can acknowledge one cause while a second becomes pending.
- **What the references say** — Portfolio defines independent expansion, MADAM DMA and media-change sources (official). Opera generates FIQ from modeled polls and separate media latches. MAME wires status-enable, media and transfer requests separately with an expansion DMA bridge (single-source per model). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Use licensed retail media on each drive family. Capture status enable, media-change and request pins and correlate with software-visible pending and DMA completion during normal reads and door changes.
- **Current implementation choice** — Keep interrupt causes independently represented, gate XBUS DMA beats on `ARMCTL == 0 && EXPRST == 0 && DMAON == 1 && DMAREQEN[20] == 1 && dipir_allows_dma`, and pause/resume armed DMA cleanly across `WR_SEL` / `ClrExpCtl(ARMCTL)` (`top-clio` §4 note 13, `board.rs` note 4, `U-1078`). Cross-reference the CD/XBUS spec for media and transfer timing.
