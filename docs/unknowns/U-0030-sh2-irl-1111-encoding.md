---
system: 32x
component: "SH-2 interrupts (IRL)"
question: "What does IRL3-IRL0 = 1111 mean: 'no request', or something else?"
impact: low
impact_note: "idle-state decode only"
---
# U-0030 — Meaning of IRL pin encoding 1111

- System: `32x`
- Component: SH-2 interrupts (IRL)
- Impact: **low** — idle-state decode only
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What does IRL3-IRL0 = 1111 mean: 'no request', or something else?

## Why it matters

1111 is not a row in the extracted Table 5.3. The idle decode matters for correctly modelling 'no external interrupt' at reset and between 32X interrupt pulses, but no 32X software should depend on exotic readings.

## What the references say

- **docs/research/sh2-deep-dive.md, §4.2** — 'Whether that encoding is no request is `unknown` from this extract.' 32X software is told not to use levels 15/13/11/9/7/1; levels 5 and 3 are absent from the forbid-list, reason not invented.

## How it could be settled

Document route: the undamaged Table 5.3 page should state it. No console ROM can drive the pins; pin-fixture measurement only if documentation fails. Until then, specs must not assert '1111 = no request' as fact.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
