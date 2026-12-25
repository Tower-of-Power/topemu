---
system: psx
component: "MDEC timing"
question: "How long does the decoder take for one block, from the last input word to the first output word?"
impact: medium
impact_note: "video streaming code that polls the status instead of using DMA"
filed_from: "[MDEC specification](../../crates/top-mdec/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4560 — MDEC decode time per block

- **Question** — How long does the decoder take for one block, from the last input word to the first output word?
- **Why it matters** — A program that polls the busy and queue bits sees data too early or too late if the time is wrong. Programs that use both DMA channels do not depend on it.
- **What the references say** — The community hardware specification gives no decode time (`doc (psx-spx)`). One reference emulator uses 512 system clocks for each block and calls it the average of long pictures, because the unit works on several blocks at once (`single-source (Mednafen)`). Another uses 448 (`single-source (DuckStation)`).
- **How it could be settled** — A hardware test that counts timer ticks between the last parameter word and the output queue leaving the empty state, per output depth.
- **Current implementation choice** — 512 system clocks for each block, one block at a time, and no time for commands and tables.
