---
system: zeebo
component: "Timing"
question: "In which order does the event loop deliver an input event, a due timer, a resume callback and a media callback that are waiting at the same time?"
impact: medium
impact_note: "game logic that depends on input arriving before or after its frame timer"
filed_from: "[ADR-0062](../adr/0062-zeebo-family.md) §5.3"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5462 — Timing: order of the event loop

- **Question** — In which order does the event loop deliver an input event, a due timer, a resume callback and a media callback that are waiting at the same time? Is there one queue or several with a priority?
- **Why it matters** — A handler can take longer than a frame timer, so several entries are often waiting when it returns. The order decides whether a game sees new input in this frame or in the next.
- **What the references say** — The developer guide says that timers, callbacks and cooperative threads share one thread of control, and does not state an order (`official` for the first part). The public BREW documentation was not read for this question.
- **How it could be settled** — The documentation of the shell's timer and resume functions; a probe applet on a console that holds the processor while a key, a timer and a callback become ready.
- **Current implementation choice** — One queue, oldest entry first. Entries that become ready on the same tick are queued as media callback, input, timers by due time and then by the order in which they were set. This is tie revision 1 of ADR-0062, and nothing implements it yet.
