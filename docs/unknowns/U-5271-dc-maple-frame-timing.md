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
- **What the references say** — The system architecture document gives the registers (timeout, clock select) and a nominal 2 Mbit/s rate; it does not give latencies.
- **How it could be settled** — A probe program measuring DMA start to interrupt for frames of several lengths with the on-chip timer; the reference emulator's behaviour as contract meanwhile.
- **Current implementation choice** — None yet (`top-maple` decodes undefined patterns as `TablePattern::Undefined` and leaves the decision to the transport).
