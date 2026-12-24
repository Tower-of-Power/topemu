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
- **What the references say** — The manual gives the divider chain (`official`): oscillator ÷ 3 is the state clock and a cycle has 5 states. The instruction timing diagram that shows the strobes per state is a figure and was read only as text, so the state numbers are `unverified`. `INT` is sampled every machine cycle during `ALE`, except in the first cycle of a two-cycle instruction (`official`); a later text says T1 is sampled at the start of state 3, or state 4 on later devices (`single-source`). No statement of the entry length was found; it is described as behaving like a `CALL`. [MAME's processor source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/cpu/mcs48/mcs48.cpp) works per instruction and has no strobe positions. Its notes report two hardware tests of the timer that it fails by two cycles: `MOV A,T` behind 31 `NOP`s after `STRT T` still reads `$FF`, and the timer interrupt is taken after 34 one-cycle instructions.
- **How it could be settled** — Read the timing diagram of the 1978 manual as an image (chapter 2), and the corresponding figure of the 8048AH data sheet. Then measure `ALE`, `WR` and the video output of a console with a logic analyser.
- **Current implementation choice** — The timer starts one cycle after `STRT T` and a request is sampled like the pin, which satisfies both tests. Interrupt entry takes two cycles. Strobes are reported per machine cycle, without a position inside it.
