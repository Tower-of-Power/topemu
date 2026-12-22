---
system: gba
component: "Undocumented MMIO"
question: "What does the boot write to 04000410 do, and are adjacent lanes decoded?"
impact: medium
impact_note: "An undocumented board control can change cold-boot behavior."
---
# U-2614 — Undocumented MMIO

**Question.** What does the boot write to 04000410 do, and are adjacent lanes decoded?

**Why it matters.** An undocumented board control can change cold-boot behavior.

**What the references say.** GBATEK records the BIOS write of FF but gives no confirmed
function. NanoBoyAdvance leaves it unmapped. See the [board
header](../../crates/top-core/src/gba/board.rs) for pinned line citations and the confidence
of the baseline.

**How it could be settled.** Probe bytes and wide reads around the port on cold and warm
starts, then compare visible hardware behavior before and after writes.

**Current implementation choice.** Open bus on read and ignore writes.
