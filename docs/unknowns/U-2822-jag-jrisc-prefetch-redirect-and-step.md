# U-2822 — Jaguar RISC prefetch, branch redirect and single-step

**Question.** Which prefetch phases corrupt external branches and MOVEI single-stepping, and how long is a local refill?

**Why it matters.** External overlays, debugger single-step and delayed branch scheduling depend on these boundaries.

**Evidence.** Atari v8 bugs 14 and 15 and the Software Reference branch restrictions are official. VJ and MAME use ordinary external branches. VJ’s optional timing estimates a two-tick JUMP and three-tick JR refill. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Sweep local/external source and destination, halfword position, wait states, taken condition, and delay-slot opcodes. Compare first issued opcode and fetched halfwords against bus timing. Repeat with external MOVEI as the first stepped instruction. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Keep ordinary branch/slot semantics and use the explicit refill estimate in note 7 until measured.
