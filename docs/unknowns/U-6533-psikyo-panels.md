---
system: arcade
component: "Psikyo panel encoding and switch contacts"
question: "How do simultaneous keys, unselected rows, diagnostic switches and the G-Taste adapter behave electrically?"
impact: medium
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6533 — Psikyo panel encoding and switch contacts

## Question

How do simultaneous keys, unselected rows, diagnostic switches and the G-Taste adapter
behave electrically?

## Why it matters

First-key selection can hide ghosting. A shared selector could lose one player or generate
extra credits.

## What the references say

Single-source. S:395–516 describes an undumped SK-G001 controller and selects one key.
S:752–762 inherits more buttons than described. D:170–181,307–335,420–432 combines rows
and leaves debug effects uncertain.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Trace encoded JAMMA contacts and PS4 returns for every row, row pairs, simultaneous
presses on both panels, held start and release. Compare service input displays with each
switch level and harness.

## Current implementation choice

The PS3-V1 and PS5 boards have a direct JAMMA harness and no panel selection. Their driver
keeps the closed contacts as state and passes every combination, opposite directions
included. Strikers 1945 II and Space Bomber connect two buttons, Sol Divide, Gunbird 2 and
Strikers 1945 III three. Daraku connects four, the last two on bits 15 and 14 for player 1
and bits 11 and 10 for player 2. Lines without a button stay open. The mahjong panels and
the G-Taste adapter have no driver yet. Do not impose an arbitrary host key priority there.
