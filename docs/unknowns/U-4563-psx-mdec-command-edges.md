---
system: psx
component: "MDEC command intake"
question: "What does a decode command with a word count of zero do, and when exactly is the data-out request set and cleared?"
impact: medium
impact_note: "status polling and the output data format"
filed_from: "[MDEC specification](../../crates/top-mdec/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4563 — MDEC command and output edge cases

- **Question** — What does a decode command with a word count of zero do, and when exactly is the data-out request set and cleared?
- **Why it matters** — The status word and the output format are what software sees. The usual DMA sequence hides most of these cases, but polling code and hardware tests do not.
- **What the references say** — The community hardware specification does not describe a zero word count. It says the data-out request is set when a block is ready and cleared after the first words of the block are read (`doc (psx-spx)`). One reference emulator takes 65,536 words for a count of zero and requests output only for 32 waiting words (`single-source (Mednafen)`). Another ends the command at once and also requests a shorter end of the data (`single-source (DuckStation)`). Both count the words of the table commands like those of a decode command, and both pack pixels the way the graphics chip reads them.
- **How it could be settled** — Hardware tests that read the status after each written word, and that read the output of a known block in each depth.
- **Current implementation choice** — A zero word count opens no command. The data-out request follows a full output queue of 32 words.
