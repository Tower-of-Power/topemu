---
system: dc
component: "Maple transport"
question: "How long does a Maple frame take on the wire, what is the reply latency, and what happens when a transfer started at vertical blank runs past the next one or meets an undefined table pattern?"
impact: medium
impact_note: "input latency and the DMA-end interrupt instant"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5271 — Maple transport: frame timing and overrun

- **Question** — Bit rate and framing overhead per frame, device reply latency, the timeout before the no-response word is stored, the behaviour of the vertical-blank overrun interrupt, and what table patterns 1, 5 and 6 do.
- **Why it matters** — The instant of the Maple DMA-end interrupt is visible to programs, and input polling at vertical blank depends on it.
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture*, §5.1 and §8.4.1.2 (official): 2 or 1 Mbit/s, a timeout from the start of sending in units of 20 ns (300 µs after reset), about 160 µs for a pattern-7 entry, and a start delay in units of 1.3 ms. A frame has a start pattern, the data, eight parity bits and an end pattern. A transfer that runs into vertical blanking raises an interrupt and goes on. The document gives neither the length of the two patterns nor device latencies, and says nothing about patterns 1, 5 and 6 beyond an "illegal instruction" interrupt.
- **How it could be settled** — A probe program measuring DMA start to interrupt for frames of several lengths with the on-chip timer; the reference emulator's behaviour as contract meanwhile.
- **Current implementation choice** — `top_holly::maple` walks the table and gives its owner the timeout, the delay and the bit rate; `top-machine-dc` charges the bits of the words and the parity byte, without the two patterns, and lets a device answer at once. The patterns other than 7 take 10 µs. Patterns 1, 5 and 6 raise the illegal command interrupt and end the transfer.
