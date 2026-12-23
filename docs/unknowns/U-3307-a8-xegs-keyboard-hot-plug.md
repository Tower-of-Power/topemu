---
system: a8
component: "XEGS detachable keyboard"
question: "Does inserting or removing the keyboard produce transient sense or scan levels?"
impact: low
impact_note: "could affect a guest sampling TRIG2 or scanning keys during a physical hot plug"
---
# U-3307 — XEGS keyboard hot-plug transients

**Question** — During physical plug insertion or removal, what are the relative
timings of the presence line and the keyboard matrix connections?

**Why it matters** — The guest can sample the live presence level or observe
a POKEY scan while the plug is moving.

**What the specifications say** — The motherboard header in
`crates/top-machine-a8/src/lib.rs`, quirks 4 and 7, and ADR-0039 §3 specify
the connected and detached levels and the normal chip sampling. They give no
connector contact order or transient timing.

**How it could be settled** — Measure TRIG2, KR1 and KR2 during insertion
and removal on an XEGS with scanning enabled and a switch held.

**Current implementation choice** — Change the connection and electrical
levels at the accepted input tick. The host contact state is cleared on
detach. Normal GTIA latch and POKEY debounce rules still apply.
