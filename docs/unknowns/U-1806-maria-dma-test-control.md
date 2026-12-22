---
system: a7800
component: "MARIA CTRL DMA test encodings"
question: "What do DM=00 and DM=01 do on retail parts, and when do normal mid-field enable and disable changes reach the sequencer?"
impact: medium
impact_note: "Test encodings and late writes may change when the bus first belongs to SALLY."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1806 — MARIA CTRL DMA test encodings

**Question** — What do DM=00 and DM=01 do on retail parts, and when do normal mid-field enable and disable changes reach the sequencer?

**Why it matters** — Test encodings and late writes may change when the bus first belongs to SALLY.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). Atari describes both as test modes \[1]. A7800/MAME retain the enable latch and js7800/ProSystem only run DMA for DM=10 \[3]–\[5]. The 1984 schematic model suggests distinct forced DLL and DL paths \[11].

**How it could be settled** — Trace both normal encodings around the dot-28 and frame-start events. Use schematic analysis first for the test paths, then compare controlled traces on a suitable lab unit.

**Current implementation choice** — DM=00/01 preserve enable. Sample normal DMA enable at the next pass and retain the current zone until a normal advance or first-entry reload.
