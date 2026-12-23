---
system: tdo
component: "Watchdog and in-flight reset domains"
question: "Which pipeline, DMA, timer and media states survive each reset, and which edges mark assertion and release?"
impact: high
impact_note: "a reset during active CEL, scanout or CD transfer can lose queued work or publish a stale interrupt"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1009 — Watchdog and in-flight reset domains

- **Question** — Which pipeline, DMA, timer and media states survive each reset, and which edges mark assertion and release?
- **Why it matters** — A reset during active CEL, scanout or CD transfer can lose queued work or publish a stale interrupt.
- **What the references say** — The vendor lists power, watchdog, diagnostic, plain soft and DIPIR reset classes (official). Opera retains scan and timer state during software reset and handles selected actor resets. MAME's board callback reselects ROM1 and resets the ARM (single-source per model). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Capture CPU reset, clock, bus grants and interrupt state during plain and media-change reset with active DMA. Survey watchdog behavior where fitted and identify diagnostic reset access on named boards.
- **Current implementation choice** — Use the documented reset classes and pinned Opera retention behavior where the design document leaves retail timing unspecified. On `SOFTRES | CLRDIP`, shift `DPR == 1` latches to `0x4000 | dev` and clear `DPR == 0` latches to `0x0000` (erasing stale `OLDDPR`, emulator consensus), and per official *Opera Hardware Specification* §3.22.1 clear CLIO's XBUS host registers including `DMAREQEN[20] = 0` (`top-clio` §4 note 15, `board.rs` note 8, `U-1078`).
