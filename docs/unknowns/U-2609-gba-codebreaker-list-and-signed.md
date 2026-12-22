---
system: gba
component: "CodeBreaker"
question: "Is the type `5` count in bytes or halfwords, and are `B`/`C` signed?"
impact: low
impact_note: "type `5` lists are rejected."
filed_from: "[GBA cheat format spec](../../crates/top-cheats/src/gba.rs) (#633)"
---
# U-2609 — GBA CodeBreaker list write and signed compares

**Question.** Does the count of a type `5` code name bytes or halfwords, and are types `B` and `C` signed?

**Why it matters.** A wrong length consumes the wrong number of lines, which also desynchronises the rest of the list.

**Evidence.** GBATEK (`gbatek.htm:6356-6378`) illustrates type `5` with bytes and calls `B`/`C` signed. mGBA counts halfwords and compares the zero-extended values. EnHacklopedia lists neither form. See the [cheat format spec](../../crates/top-cheats/src/gba.rs).

**How to settle it.** Run type `5`, `B` and `C` probes on a real CodeBreaker.

**Current choice.** Type `5` is unsupported; `B` and `C` compare as signed 16-bit.
