---
system: gba
component: "Internal WRAM control"
question: "How do bit 0 remapping, bit 5 fallback and fast/lock settings interact across board revisions?"
impact: medium
impact_note: "Alternate executable mappings affect protection, wait timing and deliberate lockup probes."
---
# U-2613 — Internal WRAM control

**Question.** How do bit 0 remapping, bit 5 fallback and fast/lock settings interact across
board revisions?

**Why it matters.** Alternate executable mappings affect protection, wait timing and
deliberate lockup probes.

**What the references say.** GBATEK combines older disable wording with a later report that
bit 0 swaps the 00/01 and 02/03 pairs. It reports field E working on GBA/SP and locking
Micro. NanoBoyAdvance omits the register. See the [board
header](../../crates/top-core/src/gba/board.rs) for pinned line citations and the confidence
of the baseline.

**How it could be settled.** Use cartridge-resident code to sweep bits 0/5 and fields D–F
with separately identified AGB, AGS and OXY boards. Recover lock probes by power cycle.

**Current implementation choice.** Use the reported pair swap, IWRAM fallback and
named-board wait settings.
