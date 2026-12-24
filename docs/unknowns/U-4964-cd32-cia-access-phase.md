---
system: cd32
component: "8520 CIA bus access"
question: "At which phases of the E clock does the CD32 accept a processor access to a CIA, and when does the bus cycle end?"
impact: medium
impact_note: "delay loops made of CIA reads run at the wrong speed"
filed_from: "[8520 bus access](../../crates/top-cia8520/src/access.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4964 — E-clock phases of a CIA access

- **Question** — How long before the register slot must an access arrive to be served in the same `E` clock, how long after it does the 68EC020 get its acknowledge, and does Akiko behave here as Gayle does in the Amiga 1200?
- **Why it matters** — Programs read a CIA register in a loop as a delay that does not depend on the processor. The model decides whether such a loop takes one or two `E` clocks for each read.
- **What the references say** — The Hardware Reference Manual only says that the 8520 runs from the `E` clock. WinUAE has three sets of phases and uses the one it names after Gayle for its CD32 model. With it, two reads in a row are two `E` clocks apart; with the set for the 68000 machines they are one apart. It gives no source.
- **How it could be settled** — A test program on a console that counts a long run of CIA reads with a timer, and the same after a varied delay.
- **Current implementation choice** — `crates/top-cia8520/src/access.rs` follows WinUAE's phases.
