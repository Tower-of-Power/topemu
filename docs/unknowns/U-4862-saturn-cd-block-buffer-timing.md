---
system: saturn
component: "CD block buffer"
question: "When does a sector read from the disc become visible in the CD block buffer and its interrupt flags?"
impact: high
impact_note: "streaming of video and sound"
filed_from: "[CD block](../../crates/top-cdblock/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4862 — Time from a disc sector to the CD block buffer

- **Question** — How long after a sector passes under the head do its buffer block, the partition count and the CSCT flag change? What happens to the drive when the pool is full, and how soon does it go on?
- **Why it matters** — Streaming programs keep the buffer nearly full. The pause and restart rule decides whether they stutter.
- **What the references say** — No public manual of the block registers has been located. The sector rate, 75 or 150 a second, is that of the disc format (derived for the rate, unknown for the rest).
- **How it could be settled** — The reference emulator first (plan ticket R-10); then a console program that logs the flags and counts against a timer.
- **Current implementation choice** — None. The crate has no drive yet (plan ticket CDB-02).
