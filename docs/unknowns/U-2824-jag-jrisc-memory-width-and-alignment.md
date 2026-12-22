---
system: jaguar
component: "Local width and external alignment"
question: "What data and byte lanes are used for each misaligned access and each subword or phrase opcode targeting local SRAM?"
impact: high
impact_note: "The result can change a graphics lookup, an audio buffer or an adjacent mailbox."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2824 — Jaguar RISC local width and external alignment

**Question.** What data and byte lanes are used for each misaligned access and each subword or phrase opcode targeting local SRAM?

**Why it matters.** The result can change a graphics lookup, an audio buffer or an adjacent mailbox.

**Evidence.** The manuals specify valid alignment and a 32-bit local path (official). VJ and MAME disagree on local subword store data and local GPU phrase behavior. Some unaligned GPU external paths differ even within VJ. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Fill SRAM and external RAM with distinct lane patterns. Sweep each opcode over address low bits 0–7, the ends of SRAM, MMIO vs SRAM, and differing external device widths. Read back complete rows and capture bus lanes. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Use note 8’s documented valid widths, containing-row local subword rule, and named VJ value and alignment baselines.
