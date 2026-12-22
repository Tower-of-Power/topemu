---
system: gba
component: "Prefetch turnaround"
question: "When do WAITCNT transitions or Game Pak data accesses cancel a partially completed prefetch?"
impact: medium
impact_note: "The extra wait changes ROM instruction and DMA timing."
---
# U-2616 — Prefetch turnaround

**Question.** When do WAITCNT transitions or Game Pak data accesses cancel a partially
completed prefetch?

**Why it matters.** The extra wait changes ROM instruction and DMA timing.

**What the references say.** NanoBoyAdvance checks the final halfword phases, keeps the
latched duty and forces an N-equivalent miss after disable. Mesen2 tracks halfword
completion separately. See the [board header](../../crates/top-core/src/gba/board.rs) for
pinned line citations and the confidence of the baseline.

**How it could be settled.** Perform ROM data reads and WAITCNT writes at every halfword
phase in all three windows and compare subsequent timed code fetches.

**Current implementation choice.** Use the reference turnaround and WAITCNT-disable rules.
