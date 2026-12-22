---
system: jaguar
component: "Pipeline and interrupt entry"
question: "When do issue, writeback, local memory service, and interrupt entry occur on each core?"
impact: high
impact_note: "Cycle errors can shift host polling, audio IRQ service and GPU handshakes."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2820 — Jaguar RISC pipeline and interrupt entry

**Question.** When do issue, writeback, local memory service, and interrupt entry occur on each core?

**Why it matters.** Cycle errors can shift host polling, audio IRQ service and GPU handshakes.

**Evidence.** Atari v8 and the Software Reference describe the pipeline and writeback cycles (official). The pinned VJ timing analysis gives GPU-model estimates and a simulated external-load latency. It does not give a retail trace. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Run synthetic dependent and independent ALU, LOAD, STORE, MOVEI and DIV chains on both cores. Sweep the IRQ edge, local fetch alignment, and stack location. Log timer deltas and observe bus request, grant and write strobes. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Use the documented issue and writeback cycles and the bounded estimates in notes 6–9. Add arbiter wait states at the actual request.

The initial core uses local longword fetches as the decode supply, local data
service on issue+1 (issue+3 for indexed addressing), and writeback on the next
tick. It consumes a completed gateway response when the local port is free.
The interrupt stack request becomes eligible four ticks after recognition.
For colliding writes the oldest ready result takes the port, with a matching
read seeing that value on the same tick.
