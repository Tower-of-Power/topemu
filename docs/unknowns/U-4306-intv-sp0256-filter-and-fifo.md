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
- **What the references say** — The General Instrument SP0256 data sheet and applications manual describe the 12-pole filter, the parameter coding and the 10 kHz output. The Intellivision Wiki describes the two addresses and the FIFO. Quantisation steps inside the filter and FIFO corner cases are not in those documents. The serial microcode format is not in the manufacturer documents either: it comes from a community reverse-engineering write-up (single-source).
- **How it could be settled** — Capture the digital output of an SP0256-012 for known phrases; exercise the FIFO with a probe cartridge.
- **Current implementation choice** — Implement the filter as specified in the data sheet with the reference emulator's documented output as the audible contract; the FIFO holds 64 decles, overflow drops the written decle, reset empties it.
