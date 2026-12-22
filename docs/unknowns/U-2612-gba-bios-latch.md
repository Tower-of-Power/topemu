---
system: gba
component: "BIOS protection"
question: "Does a legal BIOS data read replace the protected BIOS opcode residue?"
impact: medium
impact_note: "Guest code can distinguish BIOS service exit paths or test a custom synthetic firmware."
---
# U-2612 — BIOS protection

**Question.** Does a legal BIOS data read replace the protected BIOS opcode residue?

**Why it matters.** Guest code can distinguish BIOS service exit paths or test a custom
synthetic firmware.

**What the references say.** GBATEK describes the last fetched instruction. NanoBoyAdvance
updates the aligned word on every successful BIOS read. See the [board
header](../../crates/top-core/src/gba/board.rs) for pinned line citations and the confidence
of the baseline.

**How it could be settled.** Compare protected reads after verified BIOS paths with distinct
final instruction and data reads; use a boot fixture if available.

**Current implementation choice.** Use the aligned word from the last successful BIOS read.
