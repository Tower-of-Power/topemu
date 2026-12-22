---
system: sg1000 / sc3000
component: "Undriven bus levels"
question: "Which byte is sampled at interrupt acknowledge, and what drives D7:5 on an odd SG pad read?"
impact: low
impact_note: "IM 0 and unmasked pad reads"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0528 · What drives interrupt acknowledge and unused SG pad bits?

**Question and impact.** Which byte does the SG or SC CPU sample during maskable interrupt acknowledge, and what drives D7:5 on an odd pad read on a bare SG? These determine the IM 0 instruction and the result of unmasked joystick comparisons.

**Evidence and current choice.** The [Z80 manual](https://www.zilog.com/docs/z80/um0080.pdf) describes the external IM 0 opcode and RST encoding (`official`). Use $FF (RST $38) as the project default. The SG/SC acknowledge byte is `unknown`. For SG pad D7:5 use 111, as in the pinned driver and empty-slot model cited in the `system spec` (`crates/top-core/src/sms/io.rs`) (`single-source`). Pull-ups versus floating data remain `unknown`. The floating reads measured on an SC-3000H ([U-0521](U-0521-sc-bus-contention.md)) show that an undriven bus on this family need not read as $FF.

## How to settle it

Record board revision, chip markings, cartridge wiring and expansion contents.
Both probes run from a cartridge without a logic analyser.

1. **Interrupt acknowledge.** Use IM 2, where the acknowledge byte `b` selects the
   vector at `I`×256 + `b`. Fill a 257-byte ROM table with only two values, $41
   and $44, so every vector lands on one of four non-overlapping jumps at $4141,
   $4144, $4441 and $4444. The handler reached gives the table value at `b`. Use
   eight tables, the k-th holding $44 where bit k of the offset is set, to recover
   all eight bits (entry 256 repeats entry 0). Take each interrupt from `HALT`
   and from a `NOP` run in ROM, then in work RAM, sweeping `R`. Keep a histogram,
   since the eight passes only combine if the byte is stable.
2. **Unused pad bits, bare SG.** Read $C1 and $DD through `IN r,(C)` and
   `IN A,(n)`, with no buttons held and with each one held, after setting `R` so
   the refreshed ROM byte has D7:5 equal to 000, 111, 101 and 010. Constant 111
   supports pull-ups. Values following the ROM byte or the operand support
   residue. Repeat with a keyboard expansion fitted.

If a result is unstable, capture D7:0 with /M1, /IORQ and /RD, and trace the
buffer enables and pull resistors.
