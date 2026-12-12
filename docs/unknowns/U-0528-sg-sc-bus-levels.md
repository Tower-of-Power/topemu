<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0528 · What drives interrupt acknowledge and unused SG pad bits?

**Question and impact.** Which byte does the SG or SC CPU sample during maskable interrupt acknowledge, and what drives D7:5 on an odd pad read on a bare SG? These determine the IM 0 instruction and the result of unmasked joystick comparisons.

**Evidence and current choice.** The [Z80 manual](https://www.zilog.com/docs/z80/um0080.pdf) describes the external IM 0 opcode and RST encoding (`official`). Use $FF (RST $38) as the project default. The SG/SC acknowledge byte is `unknown`. For SG pad D7:5 use 111, as in the pinned driver and empty-slot model cited in the [system spec](../specs/sg1000/system.md#pads-ppi-keyboard-and-tape) (`single-source`). Pull-ups versus floating data remain `unknown`.

**How to settle it.** Capture D7:0 during /M1 plus /IORQ on named SG and SC revisions. On bare SG repeat odd pad reads after different bus patterns, then trace the buffer enables and pull resistors. Record expansion and cartridge wiring.
