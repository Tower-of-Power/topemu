---
system: ngp
component: "T6W28 oscillators"
question: "What are the reload, feedback and reset rules?"
impact: medium
impact_note: pitch and noise
---
# U-1347 — T6W28 counter timing, noise feedback and reset

- System: `ngp`
- Component: T6W28
- Impact: **medium**

## Question

What are the exact tone and noise reload intervals, noise feedback width and taps, and output phase at a shift? Which state changes on a noise-control write, cold power or a board reset?

## Why it matters

The counter rules affect pitch, high-rate modulation and noise spectra. Counter and gate state across an interrupted note determine whether it resumes at the same phase.

## What the references say

See [T6W28 notes 3–5 and 7 and references](../../crates/top-psg/src/t6w28.rs#behaviour-and-quirks). ares uses reload plus one visits, shifts on alternate noise reloads and uses a 15-stage register with white taps 0 and 2 (`single-source (ares)`). Mednafen, MAME and RACE use shorter fixed noise intervals and disagree on the feedback path, zero periods and reset phase. The ares chip reset routine and NGP wrapper power method clear different state.

## How it could be settled

Capture an isolated tone at periods 0, 1, 2 and a longer period, and single-side periodic and white noise through repeated control and rate writes. Record the guest write timing alongside the output. Compare the first shifts after reset and after mode writes partway through a timer interval. Repeat with silence via attenuation and with the board source selector.

## Current implementation choice

Use the ares cold state, reload intervals, old-bit gate polarity and noise reseed behavior for the implementation fixture. This entry tracks hardware confirmation.

SND1 (#334) pinned the one phase the spec leaves open: each timer holds a countdown, a visit with a zero countdown reloads and flips, and any other visit decrements. That matches "a toggle every period plus one visits" and the cold zero counters, so every tone and the noise timer flips on the first visit after power-on. The first-visit flip is an implementation reading, not a measured fact. A hardware capture of the first edge after reset would settle it.
