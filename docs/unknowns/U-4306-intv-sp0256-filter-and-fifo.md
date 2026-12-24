---
system: intv
component: "Intellivoice"
question: "What are the exact arithmetic of the SP0256 filter and its output stage, and the edge cases of the SPB640 FIFO (reset command, overflow, reading while the speech chip fetches)?"
impact: medium
impact_note: "speech quality; speech titles hanging on status polls"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4306 — Intellivoice: sp0256 filter and fifo

- **Question** — What are the exact arithmetic of the SP0256 filter and its output stage, and the edge cases of the SPB640 FIFO (reset command, overflow, reading while the speech chip fetches)?
- **Why it matters** — Speech quality; speech titles hanging on status polls.
- **What the references say** — General Instrument's design specification (November 1981) gives the 12-pole filter, the coefficient table, the field widths, the repeat and chaining rules, a 15-bit data path and a seven-bit pulse-width converter. It does not give the noise polynomial, the behaviour of the adders on overflow, or the time the sequencer needs to fetch. The community instruction set write-up agrees on the widths but describes a repeat count of zero as "does not execute", and the page register as sticky. MAME uses a 15-bit noise register with taps `$4001`, clears the filter memory at each pitch period, and outputs eight bits. The Intellivision Wiki describes the FIFO only as 64 words of ten bits.
- **How it could be settled** — Capture the digital output of an SP0256 for known phrases, voiced and unvoiced; exercise the FIFO with a probe cartridge; look for zero repeat counts in real speech data and compare both readings.
- **Current implementation choice** — `top-sp0256` follows the design specification, including the chaining of instructions with a zero repeat count, with a sticky page register. Noise, period start and the eight-bit output follow the reference's behaviour; adders wrap at 16 bits. An empty FIFO gives silence and the sequencer resumes with the next word. The FIFO holds 64 words, a write to a full FIFO is lost, bit 10 empties it and resets the processor, and a branch to it discards a partly read word. The serial order inside a ROM byte is least significant bit first; a dump stored in the opposite order must be reversed by the owner of the ROM.
