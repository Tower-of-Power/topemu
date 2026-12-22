---
system: jaguar
component: "Reset, MMIO and stopped-core state"
question: "Which values survive or appear on reset, and which host writes and interrupt sources affect a stopped or single-stepping core?"
impact: medium
impact_note: "The debugger and host startup code can observe different IRQ latches, bank selection, PC and reserved readback."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2830 — Jaguar RISC reset, mmio and stopped-core state

**Question.** Which values survive or appear on reset, and which host writes and interrupt sources affect a stopped or single-stepping core?

**Why it matters.** The debugger and host startup code can observe different IRQ latches, bank selection, PC and reserved readback.

**Evidence.** Atari defines the MMIO ports, host latches, and the restriction on clearing GO remotely (official). VJ provides write-only-port readback and different GPU/DSP stopped-IRQ handling inferred from software (single-source). The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** After cold and warm reset sample every control port, both register banks and SRAM before initialization. With each GO/step state inject each IRQ source, write PC and CTRL from each master, and sweep END bits with ordered and reversed halfword accesses. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Use notes 9, 13 and 17 for startup/stop and readback. The SRAM initialization fallback must be deterministic.

The core powers on with zero-filled SRAM. Clearing GO discards queued fetch
words and preserves already-issued arithmetic and transfers. END.BIG_INST
selects the halfword order of a fetched pair. Pixel layout belongs to the
board's pixel path.
