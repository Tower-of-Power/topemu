---
system: odyssey2
component: "Intel 8048 (MCS-48)"
question: "In which state of the machine cycle is T1 sampled on the NMOS part, and how many cycles does interrupt entry take?"
impact: low
impact_note: "line counting through T1 and interrupt latency, by one cycle at most"
filed_from: "[MCS-48 specification](../../crates/top-mcs48/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4203 — T1 sample point and interrupt entry length

- **Question** — In which state of the machine cycle is T1 sampled on the NMOS part, and how many cycles does interrupt entry take?
- **Why it matters** — The console counts picture lines through T1 and takes one interrupt per field. One machine cycle is 10 dots on the NTSC console and 9 on the PAL one.
- **What the references say** — The strobe positions that this entry first asked about are answered: the cycle timing and instruction timing figures of the 1978 Intel manual (pages 2-10 and 2-11, `official`) give the state of every strobe, port change and jump sample. They are note 13 of the specification. `INT` is sampled during `ALE`, from the middle of state 3 to the middle of state 4, except in the first cycle of a two-cycle instruction (`official`). A later text says T1 is sampled at the start of state 3, or state 4 on later devices (`single-source`). No statement of the entry length was found; it is described as behaving like a `CALL`. [MAME's processor source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/cpu/mcs48/mcs48.cpp) works per instruction and makes the entry two cycles long.
- **How it could be settled** — A logic analyser on an 8048 with a program that counts T1 edges at a stepped phase and toggles a port in its interrupt handler.
- **Current implementation choice** — All pins are taken at the start of state 3, and interrupt entry takes two cycles. A `MOVX` strobe that ends on that boundary comes before the sample. The figure shows this order for `INT`; for T0 and T1 it is a choice, which depends on the sample point asked here.
