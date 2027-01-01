---
system: arcade
component: "Psikyo polling and wake conditions"
question: "Which events can change polled RAM and status, and which iterations also do useful work?"
impact: medium
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6506 — Psikyo polling and wake conditions

## Question

Which events can change polled RAM and status, and which iterations also do useful work?

## Why it matters

Skipping a logic iteration affects timing, scores and deterministic replay, especially on
TGM2.

## What the references say

Single-source. F:511–546,883–905,1246–1249,1342–1346,1582–1584,1662–1667,1716–1720 skips
selected reads until interrupt but excludes two logic sites. S:1378–1397 offers no
hardware sleep signal.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Compare full instruction execution with event traces for masked IRQ, DMA, timer and
ordinary CPU writes. Check registers, RAM, input response and first observable edge at
every exit.

## Current implementation choice

No Psikyo driver yet. Execute all iterations. A future general fast path requires proof
and differential tests.
