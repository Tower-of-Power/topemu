---
system: a7800
component: "MARIA Holey DMA suppression and cost"
question: "Does a graphics hole end an object, or merely skip the addressed byte or character, and how much do direct and indirect holes cost?"
impact: medium
impact_note: "A wrong hole policy changes both visible overlap and the remaining time on busy scanlines."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1810 — MARIA Holey DMA suppression and cost

**Question** — Does a graphics hole end an object, or merely skip the addressed byte or character, and how much do direct and indirect holes cost?

**Why it matters** — A wrong hole policy changes both visible overlap and the remaining time on busy scanlines.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). A7800 suppresses pattern fetches but continues scanning the object and charges three on the first hole for either mode \[3]. MAME charges zero. The updated guide gives 3/6/9 for a hole object and js7800 differs from A7800 on indirect costs and the second-byte test \[2], \[4], \[5]. The early schematic lacks production hole logic \[11].

**How it could be settled** — Make objects cross both ends of a hole. Follow them with a timed colour write and observe bus reads, HPOS, overlap and HALT. Repeat in direct and both indirect widths with Kangaroo on and off.

**Current implementation choice** — Use the A7800 first-hole charge, no HPOS advance on a hole and first-address gating for a double-wide character.
