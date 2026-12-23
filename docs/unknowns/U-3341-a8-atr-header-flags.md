---
system: a8
component: "ATR write-protect byte and high size fields"
question: "Should header byte 15 write-protect the disk, and do bytes 6-7 count towards the size?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3341 — ATR write-protect byte and high size fields

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

- System — `a8`
- Impact — low — software that probes write protection
- Source keys and contract — media module

## Question

Should header byte 15 write-protect the disk, and do bytes 6-7 count towards the size?

## Why it matters

A protected image could accept writes into the delta, changing what the program sees.

## What the references say

Altirra ignores byte 15 and derives the sector count from the file length. Atari800 honours byte 15 and reads bytes 6-7 as the high size word.

## How it could be settled

Survey which tools set the byte and whether any title depends on it.

## Current implementation choice

Ignore both, as Altirra does; write protection is a mount setting.
