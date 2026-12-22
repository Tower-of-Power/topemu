---
system: sms
component: "YM2413 rhythm phase"
question: "Which of the sixteen high-hat / top-cymbal phase origins follows a phase reset?"
impact: low
impact_note: hat and cymbal timbre
filed_from: "YM2413 spec (S-SMS-FM, prior discussion) on 2026-12-07"
---
# U-0486 — YM2413 high-hat and top-cymbal phase origin

- System: `sms`
- Component: YM2413 rhythm phase
- Impact: **low** — the hat and cymbal timbre; the four snare levels are not in doubt
- Source keys: see *What the references say*.

## Question

Sixteen boolean formulas fit andete's high-hat and top-cymbal captures. They collapse to one formula once the absolute phase origin after a melodic phase reset is known. Which origin does the YM2413 use?

## Why it matters

The hat and cymbal are built from a handful of sine-table points chosen by XORs of phase bits. A mirrored origin swaps the pattern against the noise bit. Snare is settled (four codes: `0x000` +0, `0x100` +max, `0x200` −0, `0x300` −max). Top-cymbal amplitude is settled (full scale, not −3 dB). The remaining hole is the phase origin.

## What the references say

- [rhythm measurements](https://github.com/andete/ym2413/blob/master/results/rhythm/rhythm.md) — `hw-measured`. Sixteen solutions matched his captures. He identified them as equivalent up to an unknown phase origin and left a "reset phase, then enable rhythm" experiment as a TODO. The [2020 LFSR correction](https://github.com/andete/ym2413/blob/master/results/lfsr/lfsr.txt) uses simultaneous high-hat and snare to distinguish the operator-rate polynomial (`hw-measured`), leaving the absolute phase origin open. Solution 1, inverted, is the OR-of-XORs the die schedule uses.
- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:484-519`** — `single-source` for that choice of formula: `rm = (hh2 XOR hh7) OR (hh3 XOR tc5) OR (tc3 XOR tc5)`, high-hat phase `(rm << 9)` with `0xD0` or `0x34`, top cymbal `(rm << 9) | 0x100`. The top-cymbal offset was corrected to full scale after andete showed the wave reaches −255 (`9d38c34313`). The pinned oracle already has that full-scale pair. Which of the captured bits are new on that step, and which are still held, is the same schedule.
- **YM2413 Application Manual** — `official` that these slots are the rhythm instruments. No phase formula.

## How it could be settled

Reset the chip, set channel 8 and channel 9 F-numbers so the phase bits of interest walk slowly, enable rhythm, and capture high-hat and top cymbal from the first sample. Compare the first 32 noise-aligned samples against each of the sixteen formulas.

## Current implementation choice

none yet (no SMS FM code). The spec's provisional formula is the OR-of-XORs, which is one of andete's sixteen solutions.
