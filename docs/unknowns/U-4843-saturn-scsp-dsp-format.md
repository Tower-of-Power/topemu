---
system: saturn
component: "SCSP DSP"
question: "What are the SCSP DSP's step encoding, number formats and saturation points, and how are its work memories laid out on the bus?"
impact: medium
impact_note: "reverb and effects in most sound drivers"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4843 — SCSP DSP number format, step encoding and saturation

- **Question** — Which bits of the four words of a step select the inputs, the multiplier operands, the shifter, the write to delay memory and the address arithmetic? How is the 16-bit floating word of delay memory converted to and from the 24-bit internal value, and where does saturation apply? How do the two bus words of each TEMP, MEMS and MIXS entry map to its bits, and are they readable and writable while the DSP runs?
- **Why it matters** — Sound drivers load effect programs and expect the output to match; a wrong shift or conversion gives distorted or silent effects.
- **What the references say** — The SCSP User's Manual gives the block diagram of the DSP, the memories and their sizes, and the fields of a step (official for the structure). The conversion and saturation arithmetic are described only in outline (unknown in detail).
- **How it could be settled** — Plan ticket R-08 with the manual pages open and the reference emulator's arithmetic; then vectors we write (ticket SCSP-13) compared on a console by recording the output of a known program.
- **Current implementation choice** — The crate stores the coefficient, address and program words as written, decodes register offsets into the DSP memories, and neither runs a step nor exposes the work memories on the bus yet (plan ticket SCSP-07).
