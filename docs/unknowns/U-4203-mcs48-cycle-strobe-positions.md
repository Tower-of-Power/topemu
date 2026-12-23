---
system: odyssey2
component: "Intel 8048 (MCS-48)"
question: "In which states of the machine cycle are `RD`, `WR` and `PSEN` asserted and port outputs changed, when are `INT` and T1 sampled on the NMOS part, and how many cycles does interrupt entry take?"
impact: high
impact_note: "placement of every video register write against the dot clock, line counting and interrupt latency"
filed_from: "[MCS-48 specification](../../crates/top-mcs48/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4203 — Strobe and sample positions inside the machine cycle

- **Question** — In which states of the machine cycle are `RD`, `WR` and `PSEN` asserted and port outputs changed, when are `INT` and T1 sampled on the NMOS part, and how many cycles does interrupt entry take?
- **Why it matters** — One machine cycle is 10 dots on the NTSC console and 9 on the PAL one. The position of the write strobe inside the cycle decides where a mid-line register change appears, and the sample points decide the line on which a counter or interrupt fires.
- **What the references say** — The manual gives the divider chain (`official`): oscillator ÷ 3 is the state clock and a cycle has 5 states. The instruction timing diagram that shows the strobes per state is a figure and was read only as text, so the state numbers are `unverified`. `INT` is sampled every machine cycle during `ALE`, except in the first cycle of a two-cycle instruction (`official`); a later text says T1 is sampled at the start of state 3, or state 4 on later devices (`single-source`). No statement of the entry length was found; it is described as behaving like a `CALL`.
- **How it could be settled** — Read the timing diagram of the 1978 manual as an image (chapter 2), and the corresponding figure of the 8048AH data sheet. Then measure `ALE`, `WR` and the video output of a console with a logic analyser.
- **Current implementation choice** — `top-mcs48` performs all bus activity of a cycle inside one call and leaves the strobe offset to the board as a constant. It samples T1 and `INT` at the start of the cycle, uses the `INT` sample of the last cycle of each instruction, and takes two cycles for interrupt entry.
