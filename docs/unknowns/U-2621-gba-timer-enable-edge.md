---
system: gba
component: "Timer enable edge"
question: "Which old counter and reload are observable when enable meets a prescaler or cascade edge?"
impact: medium
impact_note: "IRQ timing probes and audio FIFO phase can differ by one clock."
---
# U-2621 — Timer enable edge

**Question.** Which old counter and reload are observable when enable meets a prescaler or
cascade edge?

**Why it matters.** IRQ timing probes and audio FIFO phase can differ by one clock.

**What the references say.** NanoBoyAdvance explicitly handles old FFFF on an aligned
free-running enable and orders overflow before reload/control. GBATEK documents ordinary
reload and cascade. See the [timers header](../../crates/top-core/src/gba/timers.rs) for
pinned line citations and the confidence of the baseline.

**How it could be settled.** Stop at FFFF, re-arm on every phase and capture adjacent reads
and IF while a predecessor overflows before, on and after enable.

**Current implementation choice.** Use reference event order and the old-FFFF special case.
