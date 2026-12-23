---
system: a8
component: "Processor and OS state at executable launch"
question: "Which register and OS variable values should a binary loader leave at init and run?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3346 — Processor and OS state at executable launch

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

- System — `a8`
- Impact — medium — some executables read the state they were started with
- Source keys and contract — media module

## Question

Which register and OS variable values should a binary loader leave at init and run?

## Why it matters

DOS versions differ and some programs depend on the one they were made under.

## What the references say

Altirra's loader fixes X, Y, P, STATUS, COLDST, BOOT? and DOSINI for named programs. Atari800 sets fewer of them. single-source (Altirra).

## How it could be settled

Trace DOS 2.0S and DOS 2.5 loading the same file.

## Current implementation choice

Altirra's values (media module, rules 30 and 31).
