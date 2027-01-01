---
system: arcade
component: "Strikers III conversion hardware"
question: "Which CPU, sound function, zoom aliases and timing does each conversion implement, and why is object visibility debugger-sensitive?"
impact: high
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6531 — Strikers III conversion hardware

## Question

Which CPU, sound function, zoom aliases and timing does each conversion implement, and why
is object visibility debugger-sensitive?

## Why it matters

An original-board profile could appear to boot while misidentifying both sound and video.

## What the references say

Single-source. S:581–605,904–922,1148–1200,1414–1415 reports two layouts and a YMF268-F
marking but configures OPL4. BM1045 lists HD6417098 and borrowed graphics and samples.
SK000420 has additional RAM and two logic records.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Obtain board photographs, verified chip hashes and clock measurements for each. Trace zoom
and list writes, RAM aliases, sound selects and IRQs from reset. Compare interpreter and
translated execution without debugger side effects.

## Current implementation choice

No Psikyo driver yet. Identify both sets but keep separate unverified profiles. Do not
silently substitute parent hardware.
