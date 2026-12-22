---
system: 32x
component: "PRO ORFX / CartFX-HUR"
question: "How do the kit 14 ORFX and v4 CartFX-HUR boards arbitrate PSRAM and time queued work on the console?"
impact: medium
impact_note: a lost command can stall boot or expose an incomplete frame
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0967 · PRO graphics bus and timing

**Question.** How do the kit 14 ORFX and v4 CartFX-HUR boards arbitrate
PSRAM and account for speculative reads, duplicate words, FIFO saturation
and display changes during a draw?

**Why it matters.** A lost command can stall boot or expose an incomplete
frame. ORDBG also records what the host actually placed on the bus.

**Evidence.** The ORFX kit 14 contract
([`orfx.rs`](../../crates/top-core/src/x32/pro/orfx.rs)) and the CartFX-HUR
contract ([`cartfx.rs`](../../crates/top-core/src/x32/pro/cartfx.rs)) module
headers document the reference
fork, timing estimates and related RTL with line references. Treat both
as single-source. The HUR v4 status fields differ from the reference at
higher counter indices. Neither model establishes the console timing.

**Current choice.** Decode real external word reads at the logical cartridge
address. Debugger peeks leave command state intact. ORFX validates units
before drawing and reports emulated busy time. Busy-time commands are not
delayed by a physical FIFO. CartFX-HUR retires queued work against emulated
deadlines. Retry counters are zero, with the v4 revision and queue metrics
exposed. Initial SRAM follows the deterministic reference pattern.

**Experiment.** On each board, submit uniquely numbered draws from both
SH-2s. Compare cached and uncached reads with and without simultaneous
68000 writes. Record bus strobes, first busy and idle edges, queue counters,
display selection and checksums of both buffers across reset and overload.
