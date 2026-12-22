---
system: a7800
component: "INPT sample aperture"
question: "How late in PHI2 can a TIA input change reach SALLY's sampled byte?"
impact: medium
impact_note: "Light-gun polling depends on the sample time."
filed_from: "[Atari 7800 SALLY clock specification](../../crates/top-6502/src/lib.rs) (issue #569)"
---
# U-1801 — 7800 INPT sample aperture

**Question** — How close to PHI2 falling can a change at the TIA input reach SALLY's sampled byte, including TIA propagation delay and CPU setup time?

**Why it matters** — Gun polling discriminates changes within a slow cycle. The INPT latch and live input also expose events close to the sample.

**What the references say** — In the [SALLY clock specification](../../crates/top-6502/src/lib.rs), MOS specifies NMOS read setup relative to PHI2 falling (official \[1]). A7800 reads beam position inside a TIA handler and approximates TIA slowdown only with a gun attached. js7800 refreshes the sensor around whole instructions (source inspection \[39]\[42]). Neither gives the pin aperture for a retail SALLY and TIA.

**How it could be settled** — With latch disabled, sweep a timed transition on a controller pin through a slow INPT read. Capture the input, D7, the clock and the read result. Repeat with the latch enabled and test both directions of the pin transition.

**Current implementation choice** — Capture at grant + 11 master ticks in the final MARIA dot of the slow cycle. Use that result at completion.
