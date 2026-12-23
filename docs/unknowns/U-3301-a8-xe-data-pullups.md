---
system: a8
component: "XE data bus"
question: "Which 65XE and 800XE board revisions fit data-bus pull-ups?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
---
# U-3301 — Data-bus pull-ups on 65XE and 800XE board revisions

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — Which 64 KiB XE board revisions and regions fit the data
bus pull-up network, and do they use the same pull-ups on all eight bits?

**Why it matters** — Reads of unpopulated expansion and cartridge pages
may return the previous bus byte or $FF. ANTIC can also consume that
value from an undriven page.

**What the references say** — The Altirra Hardware Reference Manual
(2026-01-02, §2.3) describes both pulled-up and floating XE boards without
a revision inventory. Altirra 4.40 offers a generic XE board mode with
a floating bus and an independently configurable RAM size (single-source,
`src/Altirra/source/constants.cpp:64–86` and
`src/ATHelpFile/source/options-hardware.xml:23–34`). MAME configures the
65XE and 800XE as 64 KiB variants with high unmapped reads (single-source,
`83e7f7b5b91124bb5ce351468b944e8415277726:src/mame/atari/atari400.cpp:640–655,2273–2289,2511–2513`).

**How it could be settled** — Inspect the data-bus nets on identified
board revisions and read from $D6xx after controlled CPU and ANTIC bus
traffic on each machine.

**Current implementation choice** — Use Altirra's floating data bus for
the 65XE and 800XE profiles. Use a board-specific change only when the
pull-up population and observed behavior are identified.
