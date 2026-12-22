---
system: jaguar
component: "GPU HIDATA clobber and phrase timing"
question: "What does every non-phrase external read place in HIDATA, and at which edge does STOREP capture it?"
impact: medium
impact_note: "A RISC interrupt handler and a subsequent phrase store can see different high words."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2825 — Jaguar RISC gpu hidata clobber and phrase timing

**Question.** What does every non-phrase external read place in HIDATA, and at which edge does STOREP capture it?

**Why it matters.** A RISC interrupt handler and a subsequent phrase store can see different high words.

**Evidence.** Atari v8 Tom bug 16 and Hardware Bugs & Warnings document the unprotected register (official). VJ and MAME keep HIDATA unchanged on normal byte, word and long loads. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Seed HIDATA and external data lanes with distinct patterns. Sweep read widths and alignments, ISR entry between LOADP and HIDATA read, and changing HIDATA between consecutive STOREPs under varied bus contention. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Use the documented phrase layout with the reference fallback for non-phrase reads. Keep their clobber timing open.
