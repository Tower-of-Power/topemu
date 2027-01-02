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

The PS3-V1, PS5 and PS5V2 boards have a direct JAMMA harness and no panel selection. The
board keeps the closed contacts as state and passes every combination of the joysticks,
opposite directions included. Gunbarich connects one button, Strikers 1945 II and Space
Bomber two. Sol Divide, Gunbird 2, Strikers 1945 III, Dragon Blaze and TGM2 connect three.
Daraku connects four, the last two on bits 15 and 14 for player 1 and bits 11 and 10 for
player 2. Lines without a button stay open.

The four-way stick of TGM2 closes one contact at a time. When the host asks for more, the
one that is closed already stays closed. From the centre the order is left, right, down,
up. Both rules are choices, since a real gate does not let the stick get there.

G-Taste starts with its panel, and a launch option fits the joystick with one button
instead. The board gets the row and the column of each held key as joystick contacts. With
several keys it gets all their lines, as if the adapter were a matrix of diodes. The
comparison reports only the first key it finds. Two keys in different rows and columns can
then look like a third one. Start has a code of its own in the same matrix. The coin,
service and test switches keep their lines, and player 2 is not connected.

Hot Debut has direct contacts: four answers and Start for each of four players, four coin lines
and two service switches. Its debug contact stays open.

A PS4 board with Mahjong panels reads the rows of every column that it selects, on both panels
at once. Several columns or keys combine, without a priority. No set with these panels has a
recipe yet.
