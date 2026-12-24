---
system: n64
component: RDP noise source
question: "Which bits of the noise registers do the dither and the alpha comparison use, which step does each pixel see outside one-cycle mode, and do the registers always run on the RCP clock?"
impact: low
impact_note: "the noise pattern on screen differs; nothing else depends on it"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (R-SPEC-RDP-PIPE)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5140 — RDP noise generator

## What is known

The combiner takes three noise bits, placed at bits 8..6 with bit 5 set. The colour dither takes three bits for each channel, the alpha dither three bits, and the alpha comparison eight. The software reference renderer uses the generator of a C library with an arbitrary seed.

The RDP-Noise repository (<https://github.com/Thar0/RDP-Noise>, commit `e7f6c7fb36c10ecec8d83fd41570080e6894a77c`) gives the source of the combiner's bits, found from pictures that a console drew: three shift registers of 29, 28 and 27 bits. A line in one-cycle mode takes one step for each pixel, and one more.

Its captures say more when solved for the states. In each capture, the two registers that can be recovered have made the same number of steps since a state with all bits set (all but the top one in the third register): between 161 and 257 million, or 2.6 to 4.1 seconds at 62.5 MHz. Four pictures of 1016 pixels that follow each other are 1787 steps apart. Equal counts by chance have a probability of one in 2^27, but no capture shows the moment of power on itself. So the registers most likely run on the RCP clock from power on, also between primitives. This is derived, not measured.

## Current code path

`noise.rs` in `top-rdp` has the three registers. They step once for each RCP clock that a command costs, and `Noise::pass` lets a machine add the clocks between commands. The combiner takes the documented bits. The dither and the alpha comparison take other bits of the same registers, which is a choice. So are two rules about the step: both combiner cycles of a pixel in two-cycle mode see the same one, and the extra clock of a line comes after its pixels. The state is saved, so a replay gives the same picture.

## How to settle

A test on the console that draws the noise of the colour dither, the alpha dither and the alpha comparison to memory, each together with that of the combiner. For the clock: two pictures with a wait of known length between them.
