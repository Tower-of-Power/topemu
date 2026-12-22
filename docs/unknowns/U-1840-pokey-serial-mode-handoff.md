---
system: a5200 / a7800
component: "POKEY serial mode handoff"
question: "How do shifter, clock and two-tone phases interact across mode changes?"
impact: medium
impact_note: "serial pin and IRQ timing"
filed_from: "POKEY chip implementation (#673)"
---
# U-1840 — POKEY serial clock and shifter handoff

**Question** — What happens to an in-flight serial edge when the clock source
changes, and what phase does an asynchronous start establish on timer 4
and the two-tone output?

**Why it matters** — Software can observe SOD and the ready flags during a
partial frame, or use timer 1/2 feedback without a serial peripheral.

**What the references say** — The POKEY module header, quirks 10 and 11,
specifies the clock modes, async odd-pulse sampling, shifter delay and
two-tone resync. It does not specify how all of their pipelines interact
during a mode handoff. U-1943 records the reference limitations.

**How it could be settled** — Probe SID, SOD, the clock pin and IRQ while
changing the clock mode or enabling two-tone with loaded and idle shifters.
Also pulse SID low and then high before the first timer 4 receive sample.

**Current implementation choice** — Retain internal clock phases and
scheduled transmit shifts across nonzero clock modes. Mode zero clears
both phases and pending internal shifts. Entering or leaving async mode
abandons a partial receive byte, and a high first async sample rearms the
start detector. An async start sets the timer 4 clock phase low so the
first pulse samples the start bit. Two-tone drives SOD from its separate
phase while the serial shifter continues with its selected clock. At a
timer pulse, two-tone uses the shifter bit after any shift already due at
that clock.
