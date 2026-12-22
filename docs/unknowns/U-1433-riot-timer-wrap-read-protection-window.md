---
system: a2600
component: "RIOT timer wrap cycle"
question: "How wide (in cycles) is the read/write protection at the `$00`→`$FF` wrap, does a TIMxT write in the window leave the flag set with the new value free-running, and do later free-run re-wraps protect the same way?"
impact: medium
impact_note: "timer polling loops and timer test ROMs land exactly on this boundary"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1433 — Exact wrap-cycle protection window for timer accesses

Reference numbers below refer to the numbered list in `crates/top-riot/src/lib.rs`.

- **Question** — The datasheet protects a timer read that lands "at the same time the interrupt occurs". What is that window in CPU cycles on silicon — exactly the effect cycle of the `$00`→`$FF` wrap, or wider — does it also protect a TIMxT write in that cycle, and does it protect accesses landing on a later free-run wrap (256 cycles after the interrupt, and every 256 cycles after)? If a TIMxT write in the window does leave the flag set, does the newly loaded counter really free-run at ÷1 until a non-wrap INTIM read or TIMxT write?
- **Why it matters** — Polling loops that read INTIM or TIMINT can land exactly on the wrap cycle; a one-cycle difference in flag clearing or free-run continuation changes the value the program measures and when its timing loop exits. Timer-threaded homebrew and timer test ROMs exercise precisely this boundary.
- **What the references say** — The datasheet protects the read in the interrupt cycle and says any timer read or write otherwise resets the flag; it does not discuss writes in the protected cycle or later wraps (official [1]). Stella protects an INTIM read or TIMxT write whose effect cycle is exactly the wrap cycle — the prescaled underflow and every later free-run re-wrap — and otherwise clears on both accesses; a protected write still installs its value, divider and prescaler phase (single-source (Stella) [2]). Gopher2600 keys protection on the counter reading `$FF` with its remaining-tick budget at zero (single-source (Gopher2600) [3]); that predicate can also fire without a counting wrap, because a load of zero underflows in the load's own step and adjacent writes after a `$FF` load can meet it. MAME clears the flag on any timer write and protects reads only while its guard against the *initial* timeout timestamp (now minus 1/(2·clock), a half cycle) has not expired; free-run re-arms do not refresh that timestamp (single-source (MAME) [4]).
- **How it could be settled** — A test ROM that loads small counts at ÷1 and ÷8 and executes INTIM reads and TIMxT writes at swept cycle offsets around the underflow (and around the first free-run re-wrap 256 cycles later), logging the returned byte, TIMINT bit 7 afterwards, and the subsequent count rate; run on real hardware.
- **Current implementation choice** — Stella's exact-effect-cycle protection for both reads and writes, applied at the first wrap and at every later free-run re-wrap (behaviour 7, `crates/top-riot/src/lib.rs`).
