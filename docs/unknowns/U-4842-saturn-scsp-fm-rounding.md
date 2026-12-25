---
system: saturn
component: "SCSP FM"
question: "How does the SCSP round and clip the modulation that one slot adds to the address of another?"
impact: medium
impact_note: "sounds made with frequency modulation"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4842 — Rounding of the SCSP frequency modulation

- **Question** — With which rounding are the two modulation inputs averaged and shifted by MDL, and what happens to a shift beyond the limit?
- **Why it matters** — A lost low bit changes the spectrum of a sound that feeds back into itself.
- **What the references say** — The SCSP manual (ST-077-R2) prints the modulation rate for each MDL value in table 4.15 and says that a shift of more than 1024 samples is brought back into 10 bits. It does not give the rounding (official for the table, unknown for the rounding).
- **How it could be settled** — The reference emulator first (plan ticket R-08); then a console recording of two slots with known samples.
- **Current implementation choice** — None. Modulation is not modelled yet.
