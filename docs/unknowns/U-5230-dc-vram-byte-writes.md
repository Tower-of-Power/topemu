---
system: dc
component: "Holly texture memory"
question: "What does a byte write from the processor do to texture memory?"
impact: low
impact_note: "programs avoid byte writes because the documents forbid them"
filed_from: "[Texture memory](../../crates/top-holly/src/vram.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5230 — Byte writes to texture memory

- **Question** — A program writes one byte to texture memory. Is the write dropped, does it change the byte, or does it write a wider unit with other data?
- **Why it matters** — A program with this mistake shows damaged or missing texture data, and only on hardware if an emulator accepts the write.
- **What the references say** — Marcus Comstedt's notes (<https://mc.pp.se/dc/pvr.html>) say that texture memory takes writes of 16 bits and more and that 8-bit writes are not possible (*secondary*, medium). They do not say what happens.
- **How it could be settled** — A test program on hardware: byte writes at the four places of a word on both paths, then a 32-bit read.
- **Current implementation choice** — The write is dropped.
