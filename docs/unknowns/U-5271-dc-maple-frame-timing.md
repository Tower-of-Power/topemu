---
system: dc
component: "Maple transport"
question: "Which receive event meets the timeout, when are replies and interrupts visible, and what do undefined patterns 1, 5 and 6 do?"
impact: medium
impact_note: "input latency and the DMA-end interrupt instant"
filed_from: "[Maple research](../research/dc/maple.md) (#2908)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5271 — Maple transport: frame timing and overrun

- **Question** — How does the timeout interact with long sends and pauses within a reply? When does the CPU see the result and DMA end? How long are reset and gun patterns, and do undefined instructions stop the walk?
- **Why it matters** — The instant of the Maple DMA-end interrupt is visible to programs, and input polling at vertical blank depends on it.
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture*, §5.1 and §8.4.1.2 (official): 2 or 1 Mbit/s, a timeout from the start of sending in units of 20 ns (300 µs after reset), about 160 µs for a pattern-7 entry, and a start delay in units of 1.3 ms. A frame has a start pattern, the data, eight parity bits and an end pattern. A transfer that runs into vertical blanking raises an interrupt and goes on. The document gives neither the length of the two patterns nor device latencies, and says nothing about patterns 1, 5 and 6 beyond an "illegal instruction" interrupt.
- **Measured subset** — [R-06, capture 6](../research/dc/maple.md#measurements-from-a-controller-with-vmu-and-jump-pack) (`hw-measured`). The main unit takes 56–58 µs to begin answering a poll after idle. The VMU takes 280–283 µs for a read and pauses between chunks. The capture lacks MSYS and interrupt timestamps. The reply of the VMU takes 5.7 ms in all, and the longest timeout that MSYS can hold is 1.31 ms, so the timeout does not limit the length of a reply.
- **Model comparison** — [R-06, reference 5](../research/dc/maple.md#host-and-dma) (`single-source`). Flycast skips unknown patterns and continues the walk.
- **How it could be settled** — Sweep MSYS around reply onset and repeat with a long write, an empty port and a streaming read. Time busy, first and last changed receive words and interrupt status against the same analyser trace. Place a known poll after each undefined pattern and record whether it runs.
- **Current implementation choice** — `top_holly::maple` walks the table and gives its owner the timeout, the delay and the bit rate. For a reply in parts, `MapleContinuation` counts the timeout from the start of sending to the first part, and again from each part to the next. The pauses inside a reply have no measured limit. `top-machine-dc` charges the bits of the words and the parity byte, without the two patterns, and lets a device answer at once. The patterns other than 7 take 10 µs. Patterns 1, 5 and 6 raise the illegal command interrupt and end the transfer.
