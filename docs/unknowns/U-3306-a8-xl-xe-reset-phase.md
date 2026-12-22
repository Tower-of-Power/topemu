---
system: a8
component: "XL/XE hardware reset"
question: "Which half of a SALLY slot first observes an asynchronous XL/XE Reset closure?"
impact: medium
impact_note: "decides whether an in-flight bus transfer takes effect during Reset"
---
# U-3306 — XL/XE hardware reset within a SALLY slot

**Question** — Can a physical Reset assertion suppress an XL/XE bus strobe
that has already been granted but has yet to reach phi2?

**Why it matters** — RAM, POKEY and cartridge state survive hardware reset.
A write interrupted by reset can decide which values that state retains.

**What the specifications say** — The motherboard header in
`crates/top-machine-a8/src/lib.rs`, quirk 5, specifies which chips see
hardware reset and which latches survive. ADR-0039 §2 specifies normal
grant, effect and completion phases. Neither establishes the subcycle
relationship between the external Reset circuit and a granted transaction.

**How it could be settled** — Measure RES, phi2 and the write strobe on an
identified XL/XE board with a Reset pulse swept across a known write cycle.

**Current implementation choice** — Record a new contact closure at its
accepted tick and deliver hardware reset at the next slot opening, including
an opening at the accepted tick. An already granted slot completes first.
Release the emulated CPU reset line at the following opening.
