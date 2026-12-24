---
system: psx
component: "MDEC command intake"
question: "How does the status count the parameters of the table commands, what does a decode command with a word count of zero do, when exactly is the data-out request cleared, and how are pixels packed into output words for each depth?"
impact: medium
impact_note: "status polling and the output data format"
filed_from: "[MDEC specification](../../crates/top-mdec/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4563 — MDEC command and output edge cases

- **Question** — How does the status count the parameters of the table commands, what does a decode command with a word count of zero do, when exactly is the data-out request cleared, and how are pixels packed into output words for each depth?
- **Why it matters** — The status word and the output format are what software sees. The usual DMA sequence hides most of these cases, but polling code and hardware tests do not.
- **What the references say** — The community hardware specification gives the parameter sizes of the table commands in bytes and values, not the status count. It does not describe a zero word count. It says the data-out request "acts a bit strange": set when a block is ready and cleared after the first words of the block are read. It gives no packing of pixels into words on the decoder page (`doc (psx-spx)`).
- **How it could be settled** — Hardware tests that read the status after each written word, and that read the output of a known block in each depth.
- **Current implementation choice** — Table commands count 16 or 32 words like a decode command. A zero word count opens no command. Table bytes and scale values are taken lowest part of the word first. Pixels are packed the way the graphics chip reads them from video memory, first pixel in the lowest bits. The data-out request is not written.
