---
system: sms
component: "YM2413 envelope floor"
question: "Does a non-attack envelope at the floor write raw level 127, or hold the level the scope reads as constant at 124?"
impact: medium
impact_note: the sample on which a note becomes raw silence
filed_from: "round-3 rework of the YM2413 spec (S-SMS-FM) on 2026-12-07"
---
# U-0490 — YM2413 envelope floor write

- System: `sms`
- Component: YM2413 envelope floor
- Impact: **medium** — the sample on which a released note becomes raw silence
- Source keys: see *What the references say*.

## Question

When a non-attack envelope sits at the floor (raw level 124 through 127), does the later update write raw level 127, or does it hold the level the scope already reads as constant?

## Why it matters

Raw silence is a raw level of exactly 127. The floor test is `(level >> 2) == 31`, which is true for 124, 125, 126 and 127. A scope trace that is constant at inferred level 124 shows the floor test. It does not show whether the register was rewritten to 127 on that update. Treating 124 and 127 as one threshold hides the write, and it hides the step on which raw silence begins.

## What the references say

- **andete, `results/20160716/small-signals.txt`** — `hw-measured` on a YM2413. The output becomes constant at inferred level 124. https://github.com/andete/ym2413/blob/master/results/20160716/small-signals.txt
- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:658-825`** — `single-source`. A non-attack update whose floor bit is set and whose damp-complete bit is clear writes 127 and adds 0. That write, and that it happens on this update, is the schedule.

## How it could be settled

On a YM2413, release a note onto the floor and capture a pin code, or an internal observation, that distinguishes a held 124 from a written 127. A constant scope reading at 124 does not by itself settle the register.

## Current implementation choice

none yet (no SMS FM code). The spec follows the die schedule and writes 127. That write is provisional. The constant-at-124 observation stays `hw-measured` and is not restated as a read of the register. A golden compares the trace. The scope reading is not a replacement pin code.
