---
system: jaguar
component: "Scoreboard collision windows"
question: "Which physical register and raw index aliases stall, and when do indexed store data and write-only destinations race?"
impact: high
impact_note: "The program can store a stale value or lose an apparently later register write."
filed_from: "[GPU/DSP RISC core spec](../../crates/top-jrisc/src/lib.rs) (issue #545)"
---
# U-2821 — Jaguar RISC scoreboard collision windows

**Question.** Which physical register and raw index aliases stall, and when do indexed store data and write-only destinations race?

**Why it matters.** The program can store a stale value or lose an apparently later register write.

**Evidence.** Atari v8 bugs 2 and 13 are official. VJ models adjacent DSP DIV/indexed-store cases and adjacent external load/overwrite on both cores. Its raw immediate alias rule is derived from its timing research. The numbered citations are in the [JRISC specification](../../crates/top-jrisc/src/lib.rs).

**How to settle it.** Sweep producer-to-consumer distance and base, index, data and bank aliases for DIV and all load sizes, with fetches from local RAM and controlled main RAM. Record target register values and store data on both cores. Record the board, CTRL version, clock region and test configuration.

**Implementation choice.** Follow note 10 readiness rules and preserve the demonstrated VJ cases. Exact simultaneous writeback priority awaits a trace.
