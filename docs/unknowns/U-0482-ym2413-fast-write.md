---
system: sms
component: "YM2413 register writes"
question: "On an SMS board, what does a write inside the 12/84 window commit, and does alias `$19` commit at the same latency as `$10`? The die edge rules are specified."
impact: medium
impact_note: "drivers that stream F-numbers inside the wait"
filed_from: "YM2413 spec (S-SMS-FM, prior discussion) on 2026-12-07"
---
# U-0482 — YM2413 write timing on an SMS board

- System: `sms`
- Component: YM2413 bus and register commit
- Impact: **medium** — a driver that streams F-numbers inside the 84-clock window
- Source keys: see *What the references say*.

## Question

On an SMS FM board, which byte is committed when a second strobe arrives before 12 φM (after an address) or 84 φM (after data), including a write one master clock early? Does an alias such as `$19` commit on the same step as `$10`?

## Why it matters

The manual only says the data will be "uncertain". The die schedule's edge rules are now specified: one shared bus byte, an edge is history `01` sampled once per operator step, the first data edge misses the matching step, a later data edge can commit on that step, an address edge cancels a pending channel commit, a non-FM address does not arm a write, and a same-step address plus data can still commit the previously selected mode register. SMS-board delay and the alias latency are the remainder. Software is not required to use the alias windows.

## What the references say

- **YM2413 Application Manual Table II-2 and §II-4** — `official`. Wait 12 master clocks after an address and 84 after data. Otherwise "data will be uncertain".
- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:233-243,328-391`** — `single-source`. The rules in the question are this schedule. A low nibble of 9–15 still matches a step and writes channel `step mod 9`. No SMS capture of those edges was found.
- **andete, `results/20151216/ksl.txt`** — `hw-measured`. Undocumented addresses alias the same registers. The note does not time `$19` against `$10`.
- **No SMS logic-analyser capture** was found.

## How it could be settled

Drive `CS`, `WE`, `A0` and `D0`–`D7` from a pattern generator locked to φM. Repeat a distinctive F-number one master clock early, on the matching step, and on the step after it. Repeat for `$19` versus `$10`.

## Current implementation choice

none yet (no SMS FM code). The spec follows the die schedule, including the alias windows as observable behaviour software need not use. A `$19` golden records the commit step and does not assert equality with `$10`.
