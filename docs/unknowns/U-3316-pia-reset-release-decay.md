---
system: a8
component: "PIA port B inputs"
question: "Does a floating PB pin released by reset decay like one released by a DDR write?"
impact: low
impact_note: affects unused pin readback after reset
---
# U-3316 — Floating PB pins released by the PIA reset

**Question** — Reset clears DDRB and so releases a pin that was driven high.
Does that pin then read high for a decay interval, as it does after a DDR
write?

**Why it matters** — Software that reads an unused PORTB input just after
Reset could read a different value.

**What the references say** — The S-A8-PIA header describes decay after a
high output is released, with DDR writes as its examples and test vector.
It does not state the reset case.

**How it could be settled** — Drive a floating pin high, pulse the RES pin
and log the readback against machine cycles.

**Current implementation choice** — Reset is a release like any other: a pin
driven high gets a fresh deadline and counts as one high release.
