---
system: a5200
component: "CONSOL power-on"
question: "Which levels do the console output pins drive at power-on, and which controller port and pot power state does that give a 5200?"
impact: low
impact_note: "only the time before software writes `CONSOL`"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1927 — Console latch and port selection before the first write

- System — `a5200`
- Impact — low — only the time before software writes `CONSOL`
- Source keys and contract — Altirra 4.40 `gtia.cpp:777, 1230–1250`; `crates/top-gtia/src/lib.rs` note 1

## Question

Which levels do the console output pins drive at power-on, and which controller port and pot power state does that give a 5200?

## Why it matters

Code that reads the keypad or pots before writing `CONSOL` sees that state.

## What the references say

Altirra starts the latch at `$F` but tells the board nothing until a write changes it, so the board stays at port 0 with pots off (single-source). No manual statement was found.

## How it could be settled

Measure the four pins of a 5200 after power-on with a program that never writes `CONSOL`, on both board revisions.

## Current implementation choice

Latch `$F`; the board starts at port 0 with pots off.
