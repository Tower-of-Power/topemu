---
system: arcade
component: "PGM Motherboard bus decode"
question: "Which aliases assert chip selects and how long do ROM, SRAM and I/O transfers hold the CPU?"
impact: high
impact_note: "Wrong lane or completion timing shifts polling, simultaneous bus users and battery writes."
filed_from: "[IGS PGM hardware study](../research/pgm/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5941 — PGM Motherboard bus decode

**Question** — Which aliases assert chip selects and how long do ROM, SRAM and I/O transfers hold the CPU?

**Why it matters** — Wrong lane or completion timing shifts polling, simultaneous bus users and battery writes.

**What the references say** — [Pinned sources](../research/pgm/README.md#references),
`single-source` throughout.
T:55–73,121–129 gives broad aliases. D:107–193,324–359 shows a narrower decode and a board clear switch. Neither gives a full per-lane wait or clear map.

**How it could be settled** — On a test board with disposable SRAM, trace AS, UDS, LDS, selects and DTACK for word and byte sweeps, including empty sockets, reset and SW3. Compare the SRAM extent before and after clear.

**Current implementation choice** — No PGM implementation yet.
Start with the documented aliases behind populated selects. Track denied requests separately and leave extra waits and unobserved holes unverified.
