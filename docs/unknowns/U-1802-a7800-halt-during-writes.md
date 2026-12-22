---
system: a7800
component: "MARIA handoff during SALLY writes"
question: "When does MARIA get the bus if HALT asserts during a fast or slow write?"
impact: medium
impact_note: "The handoff can determine which byte a DMA fetch sees."
filed_from: "[Atari 7800 SALLY clock specification](../../crates/top-6502/src/lib.rs) (issue #569)"
---
# U-1802 — MARIA handoff during SALLY writes

**Question** — What is the physical handoff latency when HALT asserts during a fast or slow write, including the consecutive writes of RMW or interrupt entry?

**Why it matters** — A DMA fetch could see the old or the new byte of a display list, and a delayed bus grant changes which phase is available for the first fetch.

**What the references say** — The [SALLY clock specification](../../crates/top-6502/src/lib.rs) cites Atari's alignment budget in MARIA dots \[37] and a board capture which shows continued SALLY drive past HALT assertion without identifying the CPU cycle as a write \[44]. MiSTer's two-stage handoff is a fit for reads and writes, and js7800 waits at instruction granularity. A7800's atomic callback gives no write-specific latency \[39]\[41]\[42]. The evidence establishes no general one-to-three CPU-cycle write penalty.

**How it could be settled** — Sweep the CPU cycle against dot 28 for a fast read and write, a slow read and write, both RMW writes and the IRQ or BRK stack pushes. Capture HALT, PHI2, R/W, address, data and a DMA select to distinguish assertion, completion and first MARIA ownership.

**Current implementation choice** — Finish the active grant before the logical pass. A pending write loses the grant under the shared SALLY rule, then runs on release. The MARIA wait deadline remains anchored at dot 28.
