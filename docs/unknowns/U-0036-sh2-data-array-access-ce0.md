---
system: 32x
component: "SH-2 cache"
question: "Settled: H §8.4.8 makes the whole 4 KiB data array RAM while CCR.CE = 0"
impact: low
impact_note: diagnostic access only
---
# U-0036 — Direct data-array access while cache is disabled (CE=0)

- System: `32x`
- Component: SH-2 cache
- Impact: **low** — diagnostic access. The basic read/write question is answered by the manual
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does a direct data-array access work while CCR.CE = 0?

**Documentary answer, 2026-11-30.** Yes. Hitachi SH7604 hardware manual §8.4.8: with CE clear the whole 4 KiB data array is usable as RAM. The access is the ordinary data-array map (C0000000 + way×0x400 + set×16 + offset), one clock, byte, word or long. A model that rejects the access while CE is clear fails this rule. The earlier note that "the combined case was never tested" is superseded by that section.

## Why it matters

Cache diagnostic homebrew and the cache test suite must be able to read and write the array with the cache disabled. Treating CE as a gate on the data-array window hides the RAM the manual describes.

## What the references say

- **Hitachi SH7604 hardware manual, §8.4.8** — CE = 0 makes the 4 KiB array RAM (`official`).
- **Same manual, §8.5.4 and figure 8.14** — with TW = 1 the first 2 KiB (ways 0 and 1) is the RAM window. That is a different configuration and is also specified.
- **docs/research/sh2-deep-dive.md, §5.3 and §9 item 11** — written when this section had not been applied. The manual outranks that paragraph.

## How it could be settled

No lab measurement is required for the basic read/write. A ROM that writes the window with CE clear and reads it back is a regression test of the manual, not a settlement of an open question.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour). The spec requires the §8.4.8 RAM behaviour.
