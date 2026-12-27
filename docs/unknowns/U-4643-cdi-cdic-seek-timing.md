---
system: cdi
component: "CDIC"
question: "How long do a seek and a disc spin-up take before the first sector arrives, and how does the time depend on the distance?"
impact: medium
impact_note: "loading times, and software that expects the first sector neither too early nor too late"
filed_from: "[CD-i research note](../research/cdi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4643 — CDIC seek and spin-up time

## Question

How long do a seek and a disc spin-up take before the first sector arrives, and how does the time
depend on the distance?

## Why it matters

A program starts a read and waits for the first sector interrupt. If the sector comes too soon the
program may not be ready, and it hangs; if it comes too late, sound and picture that were timed
against the drive fall apart.

## What the references say

No official timing was found. MAME at commit `6d6de13e5f38`,
`src/mame/philips/cdicdic.cpp:1274-1328`, gives each new read or seek a count
of six regardless of distance. Shorter waits reportedly hang some software.
The first six sector edges consume the count and only the next edge reads
the disc (`:680-706`). Reset starts both sector and audio timers one period
later (`:1431-1465`). This is one witness. A write-up of another emulator
reports 20 sectors, \[E2] of the research note.

## Current behaviour

`top-machine-cdi` schedules a shared 75 Hz edge for the drive and audio map
from the tick of the last board reset. Commands leave that phase alone.
`top-cdic` skips six edges and requests the first sector on the seventh.
An edge coincident with the command runs first (ADR-0054 §4), so the delay
is more than six and at most seven periods. A fresh seek replaces the
target and starts the wait again. The saved board clock and chip countdown
preserve both parts of the delay.

## How to resolve

Time the first data interrupt on a real player for short, middle and long
seeks, both from rest and with the disc turning. Vary the command phase
and check whether a board reset restarts the 75 Hz clock.
