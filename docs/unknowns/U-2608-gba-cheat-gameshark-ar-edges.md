---
system: gba
component: "GameShark / Action Replay"
question: "Condition operand order, block nesting, slide step sign and `D` sub-forms on real devices?"
impact: low
impact_note: "bounded to unusual code lists."
filed_from: "[GBA cheat format spec](../../crates/top-cheats/src/gba.rs) (#633)"
---
# U-2608 — GBA GameShark and Action Replay edge semantics

**Question.** What do the devices do for v3 conditional operand order, nested block conditions, `ELSE`/`ENDIF` without a block, a signed slide value step, v1/v2 `D` lines with a non-zero upper half, whether the v3 group-3 condition stops one pass or disables codes, and whether a v1/v2 `E` count means lines or codes?

**Why it matters.** A wrong reading writes RAM when the device would not.

**Evidence.** GBATEK, mGBA and SkyEmu compare memory against the operand; EnHacklopedia words several conditions reversed. mGBA closes an open block when a new one starts, SkyEmu nests. mGBA alone reads extra comparisons from the upper half of a v1 `D` line. For group 3, GBATEK says it turns off all codes (and loops until the condition holds), EnHacklopedia that it disables all codes, SkyEmu ends the current pass and mGBA rejects it. GBATEK words the `E` count as codes. mGBA compares 8/16-bit signed values zero-extended, and SkyEmu treats test 7 as a logical `AND`. See the [cheat format spec](../../crates/top-cheats/src/gba.rs).

**How to settle it.** Run small synthetic lists on real devices and observe RAM.

**Current choice.** Memory on the left; signed forms sign-extend; test 7 is a mask; group 3 stops the current pass; `E` counts lines; reject nested blocks, stray `ELSE`/`ENDIF` and non-zero `D` upper halves; add the slide step as unsigned, truncated to the size.
