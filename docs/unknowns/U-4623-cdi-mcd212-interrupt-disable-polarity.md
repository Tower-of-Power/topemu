---
system: cdi
component: "MCD212 interrupt"
question: "Do `DI1` and `DI2` disable the interrupt when set, as §3.8 says, or when clear, as the `CSR2R` bit text says?"
impact: high
impact_note: "the video interrupt drives the system tick of most titles"
filed_from: "[MCD212 registers](../../crates/top-mcd212/src/regs.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4623 — Polarity of the interrupt disable bits

## Question

Do `DI1` and `DI2` disable the interrupt when set, as §3.8 says, or when clear, as the `CSR2R`
bit text says?

## Why it matters

With the wrong polarity the player either never gets the video interrupt or gets it when it
asked for none. The operating system would hang at boot or run without its display tick.

## What the references say

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995, §3.8 and the
`CSR1W`/`CSR2W` bit descriptions say the interrupt is asserted when the flag is set and the
disable bit is clear (official, two places). The `CSR2R` bit description in §9 states the
opposite sense (official, one place). Read as an erratum in the `CSR2R` text. MAME at commit `6d6de13e5f38`,
`src/mame/philips/mcd212.cpp:363`, raises the line for either flag and does not look at the disable
bits, so it does not decide.

## Current behaviour

`Mcd212::interrupt` follows §3.8: asserted while `(IT1 and not DI1) or (IT2 and not DI2)`.

## How to resolve

The first boot of a system ROM settles it: the ROM's own handler works with one polarity only.
Until firmware is available, the reference emulator's documented behaviour.
