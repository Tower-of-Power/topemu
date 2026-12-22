---
system: jaguar
component: "ALU edge results and flags"
question: "Which flags and edge results do the saturation, multiply, floating-point helper and quick-shift instructions produce?"
impact: medium
impact_note: "The next conditional branch and fixed-point conversion can diverge even with the same destination value."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2828 — Jaguar RISC alu edge results and flags

**Question.** Which flags and edge results do the saturation, multiply, floating-point helper and quick-shift instructions produce?

**Why it matters.** The next conditional branch and fixed-point conversion can diverge even with the same destination value.

**Evidence.** Software Reference V10 annotations give flag results that differ from VJ and MAME. VJ and MAME also differ on ABS(min), exceptional carry input, MTOI and NORMI(0). For SAT32S the two emulators agree on a high-byte-only overflow check, where the manual describes a full clamp. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Seed every ZNC combination, execute one instruction, then read FLAGS and branch on each flag. Sweep quick shift count 32, carry and borrow edges, signed clamp boundaries, packed CRY, exceptional mantissas and both mismatched SAT32S high-byte/sign cases. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Use the per-variant opcode tables and the named fallbacks in notes 2–3.
