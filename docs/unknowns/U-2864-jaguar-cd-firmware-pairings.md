---
system: jaguar
component: "Stock CD firmware pairings"
question: "Which physical console K/M and expansion ROM pairings reach the documented retail or development boot milestones with their matching Butch revision? Record console and CD ROM hashes, board revisions, first fetches, TOC availability and the guest handoff for known-good licensed media on the corresponding boards."
impact: high
impact_note: independent qualification of stock boot
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2864 — Stock CD firmware pairings

- **Question** — Which physical console K/M and expansion ROM pairings reach the documented retail or development boot milestones with their matching Butch revision?
- **Why it matters** — The CD unit must run the same firmware instructions as the corresponding console and expansion configuration.
- **What the references say** — Atari documents Butch compatibility and the DRAM-loaded development BIOS. Virtual Jaguar exposes several image selections, but its BIOS mode has host assistance. See note 9. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Record console and CD ROM hashes, board revisions, first fetches, TOC availability and the guest handoff for known-good licensed media on the corresponding boards.
- **Current implementation choice** — Use the stock console ROM and CD expansion ROM for their respective roles and follow the board/revision compatibility documented by Atari.
