---
system: jaguar
component: "External arbitration and Jerry host access"
question: "Which grant and strobe phases expose Jerry’s delayed write, DMAEN hang and IOSPEED slave-read restriction?"
impact: high
impact_note: "Simultaneous DSP, GPU and OP activity can lose sample writes, hang DSP service or corrupt a displayed scanline."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2829 — Jaguar RISC external arbitration and jerry host access

**Question.** Which grant and strobe phases expose Jerry’s delayed write, DMAEN hang and IOSPEED slave-read restriction?

**Why it matters.** Simultaneous DSP, GPU and OP activity can lose sample writes, hang DSP service or corrupt a displayed scanline.

**Evidence.** Atari v8’s Tom/Jerry and Jerry lists and the 1995 Hardware Bugs & Warnings document these conditions (official). VJ models orderly external write completion and does not model the DMAEN hang. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Probe a DSP external load then store, sweeping consumption of the load, grant spacing, arbitration with OP/blitter and DMAEN. Capture bus request/grant and data. Sweep host reads of Jerry space at all IOSPEED settings. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Route traffic through the stock arbiter and retain the documented scope of the anomalies without inventing their outputs.

The initial core passes DSP DMAEN through on operand requests as specified
by the Jaguar bus contract. It completes those transfers normally, using
the JRISC header's functional fallback for undocumented lockup and bad data.
BUS_HOG applies to instruction fetch requests.
