<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1009 — Watchdog and in-flight reset domains

- **Question** — Which pipeline, DMA, timer and media states survive each reset, and which edges mark assertion and release?
- **Why it matters** — A reset during active CEL, scanout or CD transfer can lose queued work or publish a stale interrupt.
- **What the references say** — The vendor lists power, watchdog, diagnostic, plain soft and DIPIR reset classes (official). Opera retains scan and timer state during software reset and handles selected actor resets. MAME's board callback reselects ROM1 and resets the ARM (single-source per model). Pinned citations are in the [board spec](../../crates/top-core/src/tdo/board.rs).
- **How it could be settled** — Capture CPU reset, clock, bus grants and interrupt state during plain and media-change reset with active DMA. Survey watchdog behavior where fitted and identify diagnostic reset access on named boards.
- **Current implementation choice** — The board module is a documentation stub. Use the documented reset classes and pinned Opera retention behavior where the design document leaves retail timing unspecified.
