---
system: jaguar
component: "Matrix and MAC timing and state"
question: "What is MMULT’s setup, per-element cost and visible ACC state, and what happens outside the documented input range?"
impact: medium
impact_note: "Repeated matrix instructions and DSP saturation observe hidden state as well as GPR results."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2827 — Jaguar RISC matrix and mac timing and state

**Question.** What is MMULT’s setup, per-element cost and visible ACC state, and what happens outside the documented input range?

**Why it matters.** Repeated matrix instructions and DSP saturation observe hidden state as well as GPR results.

**Evidence.** Atari describes a systolic MAC using local SRAM and bank 1 (official). VJ advances a wrapped MTXA and leaves its separate ACC state unchanged. MAME does not advance the pointer. Neither establishes retail timing or an out-of-range register list. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Time N=3–15 in both stride modes with and without host I/O, then try N=0–2 and a coefficient list crossing R31. Compare consecutive products, MTXA, RESMAC and DSP D_MACHI. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Use the VJ address and normal result baseline and the official matrix window. Keep undocumented register-list overflow unknown.

The initial matrix timing gives two ticks to setup and two per element. A
coefficient list crossing R31 wraps within bank 1.
