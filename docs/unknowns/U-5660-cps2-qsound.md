---
system: arcade
component: "CPS-2 QSound parallel interface"
question: "Which event releases ready, what survives reset or a busy write, and how are bank and sample pins connected?"
impact: high
impact_note: "Command integrity and audio startup"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5660 — CPS-2 QSound parallel interface

## Question

Which event releases ready, what survives reset or a busy write, and how are bank and sample
pins connected?

## Why it matters

An early ready indication can associate one command address with a later word. A misplaced
bank update changes every affected voice.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[Q 14–46, 247–253, 286–293, 337–395] assumes a handshake, resets ready and implements zero
low bits despite an earlier duplication hypothesis. [A 170–176, 283–289, 317–337] starts
busy and also zero-fills. [Q 60–65] leaves the extra internal ROM mapping unresolved. Both
are MAME evidence.

## How it could be settled

Trace Z80 strobes, DSP INT, parallel reads, reset and sample pins on a named board with
alternating bank and offset requests. Sweep the second submit across busy. Compare Dash
separately. Check a device memory map or die study for additional address selection.

## Current implementation choice

Proposed for the first driver. Prefer the LLE handshake, one pending pair, zero low bits and
a one-read bank delay. Limit program visibility to the documented 4,096 words. Compare busy
overwrites and reset transitions explicitly.
