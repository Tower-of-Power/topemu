---
system: jaguar
component: "Reserved decode and illegal sequences"
question: "What does reserved DSP opcode 62 do, and how do unused fields and forbidden adjacent instructions affect retirement?"
impact: low
impact_note: "Opcode conformance, debuggers and machine-generated code should report consistent behavior."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2831 — Jaguar RISC reserved decode and illegal sequences

**Question.** What does reserved DSP opcode 62 do, and how do unused fields and forbidden adjacent instructions affect retirement?

**Why it matters.** Opcode conformance, debuggers and machine-generated code should report consistent behavior.

**Evidence.** Atari reserves encoding fields and prohibits branch-slot MOVEI/MOVE PC, adjacent branches, interrupted MAC chains and loads/stores immediately before MMULT (official). VJ and MAME model several of these as ordinary instruction results. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Use SRAM-only kernels with a watchdog and no active peripherals. Sweep all unused fields, PACK A=2–31, DSP opcode 62, and each sequence, with known PC and data sentinels. Repeat with IRQ injection where the errata mention it. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Use the specified ordinary effects for supported instructions and the no-op baseline for DSP opcode 62. Preserve the errata as constraints.
