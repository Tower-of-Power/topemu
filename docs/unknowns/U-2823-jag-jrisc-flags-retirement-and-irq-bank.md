---
system: jaguar
component: "FLAGS retirement and IRQ bank timing"
question: "When do the flags, register-bank selection and interrupt mask become visible after stores and control transfers?"
impact: high
impact_note: "Audio and graphics handlers rely on the bank used by their return and by the first target instruction."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2823 — Jaguar RISC flags retirement and irq bank timing

**Question.** When do the flags, register-bank selection and interrupt mask become visible after stores and control transfers?

**Why it matters.** Audio and graphics handlers rely on the bank used by their return and by the first target instruction.

**Evidence.** Atari v8 and the Software Reference give different filler counts for flags consumers (official). VJ delays the bank change for one following instruction, retires the interrupt re-check at the branch boundary and updates readable ALU flag bits early (single-source). The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Store FLAGS through direct and indexed addressing, then test immediate and padded branches, ADDC, MOVEI, and MMIO readback. Repeat for host writes and an IRQ or IRQ return, observing which physical bank receives writes. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Use the one-instruction bank window and taken-branch ordering in note 14, with arithmetic flag readiness recorded separately.

The initial model makes the FLAGS write visible at local service and uses
the prior bank through the next issue. It skips that extra bank use if the
store occupied a taken delay slot. IRQ recognition resumes after the extra
issue or the branch refill, whichever applies.
