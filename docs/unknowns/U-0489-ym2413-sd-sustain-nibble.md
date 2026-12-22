---
system: sms
component: "YM2413 snare ROM"
question: "Is the snare carrier sustain level 4 or 6?"
impact: low
impact_note: snare decay knee
filed_from: "YM2413 spec (S-SMS-FM, prior discussion) on 2026-12-07"
---
# U-0489 — YM2413 snare sustain level

- System: `sms`
- Component: YM2413 snare ROM
- Impact: **low** — the decay knee of the snare only
- Source keys: see *What the references say*.

## Question

Is the snare carrier's sustain level 4 or 6?

## Why it matters

The rest of the snare record agrees. Sustain level 4 versus 6 moves the point where the snare's decay levels off, by 6 dB. It is the one rhythm byte that still differs between the die schedule and the dumps andete and emu2413 publish.

## What the references say

- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:160`** — carrier sustain nibble 4, so the combined high-hat/snare image ends `A7 48`. Commit `a99cdd8146` (2019-12-28, "Fix snare drum sustain level") changed it from 6. `single-source` for that table. The commit message is not a YM2413 die read.
- **andete, rhythm.md** — still quotes the combined image ending `A7 68` (sustain level 6). He described his noisy measurement as within ±1 of the value he was comparing against at the time, which was 6, not 4. `hw-measured`, with that stated uncertainty. The ±1 does not confirm 4.
- **`ref: emu2413@cfcf0386c8bc1eba283cd032c5e27e75ee10d94d:emu2413.c:51`** — `A7 68`. `single-source` against the die table.

Bass drum `01 01 18 0F DF F8 6A 6D` and tom/top-cymbal `05 01 00 00 F8 AA 59 55` match across these three.

## How it could be settled

Compare a YM2413 snare, keyed with the official rhythm F-number and no extra volume, against both candidate records rendered through the same envelope. The sustain knee is the discriminator. A decap read of that one nibble settles it directly.

## Current implementation choice

none yet (no SMS FM code). The spec's provisional snare image uses sustain level 4 (`$48`).
