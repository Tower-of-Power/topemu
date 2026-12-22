---
system: gba
component: "Prefetch capacity"
question: "How do a full queue, branch or width change and a 128 KiB boundary affect refill and forward progress?"
impact: medium
impact_note: "Affected loops have visible cycle-count and occasionally progress differences."
---
# U-2615 — Prefetch capacity

**Question.** How do a full queue, branch or width change and a 128 KiB boundary affect
refill and forward progress?

**Why it matters.** Affected loops have visible cycle-count and occasionally progress
differences.

**What the references say.** NanoBoyAdvance's expired countdown continues crediting entries.
Mesen2 waits for an empty queue, models a stopped boundary and reports a Thumb-to-ARM freeze
case. See the [board header](../../crates/top-core/src/gba/board.rs) for pinned line
citations and the confidence of the baseline.

**How it could be settled.** Time bursts after enough internal work to fill the queue, then
cross a boundary or change instruction width with buffered words present.

**Current implementation choice.** Use the pinned reference's observable stream timing.
