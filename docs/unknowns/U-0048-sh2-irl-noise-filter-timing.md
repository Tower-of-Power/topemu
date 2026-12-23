---
system: 32x
component: "SH-2 interrupts (IRL)"
question: "What is the SH-2 IRL input noise-filter timing: how long must a level persist to be sampled?"
impact: low
impact_note: "sub-instruction interrupt edges only"
---
# U-0048 — IRL noise-filter timing

- System: `32x`
- Component: SH-2 interrupts (IRL)
- Impact: **low** — sub-instruction interrupt edges only
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What is the SH-2 IRL input noise-filter timing: how long must a level persist to be sampled?

## Why it matters

IRL3-0 pass a noise filter sampled between instructions, but the filter timing diagram was never copied out. It bounds how short a 32X interrupt pulse can be — relevant to H-blank-timed HINT pulses, not to ordinary level-held interrupts.

## What the references say

- **docs/research/sh2-deep-dive.md, §4.3 and Appendix** — filter existence `official` (§5.6 title/context); 'the filter timing itself was not copied out'; Appendix lists 'the IRL noise-filter timing diagram' among items not extracted (`unknown`).

## How it could be settled

Document route first: extract the timing diagram from the SH7604 hardware manual §5.6. Hardware pulse-width sweep (pin fixture) only if the diagram is missing from the full manual; a console ROM cannot shorten the 32X encoder's output pulses, so no E1.7 ROM is proposed.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::irl_samples`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
