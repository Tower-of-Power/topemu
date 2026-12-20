<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1011 — XBUS, media and DMA interrupt ordering

- **Question** — What is the observable order of poll bits, media-change latches, transfer completion and primary/secondary FIQ for overlapping XBUS events?
- **Why it matters** — The firmware driver can acknowledge one cause while a second becomes pending.
- **What the references say** — Portfolio defines independent expansion, MADAM DMA and media-change sources (official). Opera generates FIQ from modeled polls and separate media latches. MAME wires status-enable, media and transfer requests separately with an expansion DMA bridge (single-source per model). Pinned citations are in the [board spec](../../crates/top-core/src/tdo/board.rs).
- **How it could be settled** — Use licensed retail media on each drive family. Capture status enable, media-change and request pins and correlate with software-visible pending and DMA completion during normal reads and door changes.
- **Current implementation choice** — The board module is a documentation stub. Keep interrupt causes independently represented. Cross-reference the CD/XBUS spec for media and transfer timing.
