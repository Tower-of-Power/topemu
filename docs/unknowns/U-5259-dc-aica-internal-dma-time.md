---
system: dc
component: "AICA DMA"
question: "How long does the DMA inside the sound chip take, and what does a length of zero do?"
impact: low
impact_note: "a sound driver that waits for the end of the transfer sees it too early"
filed_from: "[sound](../../crates/top-dc/src/sound.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5259 — AICA: time and edge cases of the internal DMA

- **Question** — How many clocks does each word of the DMA between the sound memory and the registers take, and does it slow the sound processor down? Does a length of 0 copy nothing or the largest number of words? What do the upper 16 bits of a word in the sound memory become when registers are copied to it?
- **Why it matters** — A driver can start the DMA and do other work until the interrupt comes.
- **What the references say** — The system architecture document (§8.4.5) describes the addresses, the length, the direction and the clearing of the destination (*official*, high). It says that the start bit goes back to 0 at the end. It gives no time and no edge cases.
- **How it could be settled** — A sound driver on a console that counts loops between the start and the interrupt, for several lengths.
- **Current implementation choice** — The whole DMA happens at the write that starts it. A length of 0 copies nothing. The upper 16 bits are zero.
