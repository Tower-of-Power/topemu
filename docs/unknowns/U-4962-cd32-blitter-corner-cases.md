---
system: cd32
component: "Blitter"
question: "Which bits enter BLTBDAT from the left when the processor writes it, in which direction is the line texture read, and what do DOFF and both fill bits together do?"
impact: low
impact_note: "textured lines and blits with a preloaded, shifted B register"
filed_from: "[Blitter engine](../../crates/top-aga/src/blit.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4962 — Blitter corner cases

- **Question** — Four points are open. (1) The B register is shifted when it is written; are the vacated bits zero, or the bits of the value it held before? (2) The B shift names the first texture bit of a line; do the next pixels take lower or higher bits? (3) What does the fill unit do with `EFE` and `IFE` both set? (4) Does the D pointer still advance when `DOFF` suppresses the output, and is the slot used?
- **Why it matters** — Programs preload B as a pattern with a shift, and draw dashed lines.
- **What the references say** — Amiga Hardware Reference Manual, chapter 6: writing a data register draws the data through the shifter, and the B shift is "the bit number at which to start the line texture (zero means the last significant bit)" (official). It does not answer the four points.
- **How it could be settled** — The Blitter programs of the external OCS test suite with their reference pictures (tickets R-9 and T-3), or the reference emulator (ticket R-1).
- **Current implementation choice** — `crates/top-aga`: the previous value enters from the left; the texture is read towards lower bits and wraps from bit 0 to bit 15; exclusive fill wins; with `DOFF` the pointer advances and nothing is written.
