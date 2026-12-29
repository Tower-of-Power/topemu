---
system: arcade
component: "Midway Zeus — Timekeeper and PIC time"
question: "Which clock backs each service and which stores share write enables, reset and battery domains?"
impact: medium
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6383 — Timekeeper and PIC time

## Question

Which clock backs each service and which stores share write enables, reset and
battery domains?

## Why it matters

Audits, time-setting and snapshots can disagree across a rollover or restart.

## What the references say

I pp. 33,47 describes retained time. B 302–358,1488–1499 adds M48T35 and ZPRAM
on Zeus II. J 499–629 models a PIC clock and NVRAM. R 119–131,286–351
describes a separate clock view.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Set a time near midnight through diagnostics, compare both read paths through
rollover, hold the read latch and repeat after warm and cold resets. Test two
writes per arm on each window.

## Current implementation choice

No Zeus driver yet. Use a deterministic seed and emulated ticks. Keep protocol
views and storage separate pending evidence of a shared time source.
