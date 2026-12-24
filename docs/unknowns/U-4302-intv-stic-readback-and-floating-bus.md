---
system: intv
component: "STIC registers and bus"
question: "What do the addresses $40 to $7F return, and what do register and graphics-memory reads return outside the access windows?"
impact: medium
impact_note: "programs that read back registers; open-bus reads"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4302 — STIC registers and bus: stic readback and floating bus

- **Question** — What do the addresses `$40` to `$7F` return, and what do register and graphics-memory reads return outside the access windows?
- **Why it matters** — Programs that read back registers; open-bus reads.
- **What the references say** — Settled since filing: unimplemented bits read as one within 14 bits, bits 15:14 read as zero, the collision bit of an object with itself reads as zero (the reference emulator and MAME agree), and a write outside the window is dropped. Still open:
  1. `$40` to `$7F` inside the register window: a read-only repeat of the registers (Intellivision Wiki), GRAM bytes `$40` to `$7F` (reference emulator), or reserved (SDK-1600 memory map).
  2. A register read outside the window: the address masked with `$0E` (reference emulator only; the SDK-1600 notes say "garbage").
  3. A GROM or GRAM read outside the window: "garbage" in the notes.
- **How it could be settled** — Read every address from `$00` to `$7F` in both windows and during the picture on a console, after writing all zeros and all ones and filling GRAM with a pattern.
- **Current implementation choice** — The register repeat for item 1, the masked address for item 2, `$FFFF` for item 3 and for unmapped addresses.
