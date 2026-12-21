# U-2608 — GBA GameShark and Action Replay edge semantics

**Question.** What do the devices do for v3 conditional operand order, nested block conditions, `ELSE`/`ENDIF` without a block, a signed slide value step, and v1/v2 `D` lines with a non-zero upper half?

**Why it matters.** A wrong reading writes RAM when the device would not.

**Evidence.** GBATEK, mGBA and SkyEmu compare memory against the operand; EnHacklopedia words several conditions reversed. mGBA closes an open block when a new one starts, SkyEmu nests. mGBA alone reads extra comparisons from the upper half of a v1 `D` line. See the [cheat format spec](../../crates/top-cheats/src/gba.rs).

**How to settle it.** Run small synthetic lists on real devices and observe RAM.

**Current choice.** Memory on the left; reject nested blocks, stray `ELSE`/`ENDIF` and non-zero `D` upper halves; add the slide step as unsigned, truncated to the size.
