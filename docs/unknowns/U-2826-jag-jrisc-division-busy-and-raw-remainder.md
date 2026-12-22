---
system: jaguar
component: "Divider mode, remainder and restart"
question: "What is the exact remainder/restart edge and what quotient and remainder survive the consecutive-divider fault?"
impact: medium
impact_note: "Divide pipelines affect both audio output and software that recovers the raw remainder or stores the quotient."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2826 — Jaguar RISC divider mode, remainder and restart

**Question.** What is the exact remainder/restart edge and what quotient and remainder survive the consecutive-divider fault?

**Why it matters.** Divide pipelines affect both audio output and software that recovers the raw remainder or stores the quotient.

**Evidence.** Atari v8 documents a one-idle-tick counter reset erratum but prints inconsistent DSP DIVCTRL mode bits compared with V10. VJ uses bit 0 and a non-restoring 33-bit partial remainder. MAME computes a canonical remainder. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Sweep DIVCTRL bits alone, zero, exact multiples, divisors with bit 31 set and fixed-point overflow. Vary second DIV issue separation 0–20 ticks and depend on source, dividend or neither, with and without a dependent filler. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Model the bit-0 mode and 16-tick divider from note 4. Use the normal reference result when the corrupted result is unknown.
