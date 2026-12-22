---
system: a5200 / a7800
component: "POKEY overlapping reloads"
question: "Which stages win coincident STIMER and two-tone reloads or successive fast-pot changes?"
impact: medium
impact_note: "closely timed IRQ and pot reads"
filed_from: "POKEY chip implementation (#673)"
---
# U-1841 — POKEY coincident reload and mode-change stages

**Question** — Which reload wins if STIMER and two-tone resync mature at
the same clock, and how do rapid SKCTL pot-mode writes traverse the
pot-clock pipeline?

**Why it matters** — Tightly timed serial or analog probes can shift
timer 1/2 audio and IRQ edges, or expose a different live pot count.

**What the references say** — The POKEY module header describes STIMER,
two-tone resync and the pot mode delay separately. U-1937, U-1942 and
U-1943 describe related timing limits. The combined cases lack a timing
trace.

**How it could be settled** — Sweep STIMER across two-tone resync and read
IRQST at the first subsequent borrows. Alternate SKCTL fast pot mode on
consecutive input clocks near a slow tap and sample each POT register.

**Current implementation choice** — STIMER's staged reload wins an exact
tie with two-tone resync. A new fast-pot selection supersedes one that
has yet to take effect. On a comparator crossing at a count step, latch
the previous stable count. Apply due audio waveform transitions with
the audio controls at the output cut, using the phased polynomial taps
captured at the timer pulse.
