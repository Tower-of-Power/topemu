---
system: a2600
component: "RIOT interval timer"
question: "When an INTIM read ends the free run, does the prescaler resume on its free-cycling phase or restart (and if it restarts, does the first decrement come after 1 cycle or a full divider)?"
impact: medium
impact_note: "elapsed-time readers that keep timing after underflow see up to one prescaler count of error"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1431 — Prescaler phase after an INTIM read ends the free run

Reference numbers below refer to the numbered list in `crates/top-riot/src/lib.rs`.

- **Question** — When a post-underflow INTIM read clears the timer flag and ends the ÷1 free run, does the prescaler resume on its continuously cycling phase, restart with its phase reset at the read, or restart and decrement immediately? Equivalently: how many cycles after that read does the next prescaled decrement land — anywhere from 1 to D, or exactly D?
- **Why it matters** — Programs that read INTIM after underflow to measure elapsed time (the datasheet's own worked example) and then keep timing with the same prescaler see a phase error of up to one prescaler count (8/64/1024 cycles) depending on the answer.
- **What the references say** — The datasheet says only that reading the timer after the interrupt resets the interrupt; it does not describe the prescaler phase on re-arm (official [1]). Stella keeps the prescaler phase cycling through the free run, so the next prescaled decrement lands on the next phase boundary, 1–D cycles after the read (single-source (Stella) [2]). Gopher2600 clears the flag on the read step and decrements the counter in that same step cycle, then waits a full divider (single-source (Gopher2600) [3]). MAME restarts the countdown from the value read with the first decrement effectively one cycle after the read (single-source (MAME) [4]).
- **How it could be settled** — A test ROM: load a known value at ÷64, wait past underflow, read INTIM once at a known cycle, then read TIMINT/INTIM at each following cycle to find the first post-read decrement; repeat with the read at several offsets after underflow to distinguish free-cycling phase from reset phase, on real hardware.
- **Current implementation choice** — The Stella behaviour (free-cycling phase, next prescaled decrement on the next boundary), because Stella is the contract on divergence (plan D1). See behaviours 6 and 8 (`crates/top-riot/src/lib.rs`).
