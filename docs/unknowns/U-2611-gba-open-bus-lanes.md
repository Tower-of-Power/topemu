---
system: gba
component: "Open bus"
question: "Which prior beats drive the two Thumb halfword lanes, and which partial MMIO holes drive zero?"
impact: medium
impact_note: "Thumb loads from write-only and mixed-width registers can expose different values."
---
# U-2611 — Open bus

**Question.** Which prior beats drive the two Thumb halfword lanes, and which partial MMIO
holes drive zero?

**Why it matters.** Thumb loads from write-only and mixed-width registers can expose
different values.

**What the references say.** NanoBoyAdvance uses pipeline halfwords and per-byte MMIO
decode. GBATEK describes retained IWRAM lanes and an aligned MMIO word rule. Mesen2 tracks
individual bus lanes. See the [board header](../../crates/top-core/src/gba/board.rs) for
pinned line citations and the confidence of the baseline.

**How it could be settled.** Use distinct halfwords for instruction beats and previous LDR
results, then sample aligned and unaligned reads across unused and mixed MMIO words.

**Current implementation choice.** Use the reference pipeline and MMIO lane table.
