---
system: arcade
component: "PS4 monitors and seats"
question: "Which monitor does each head of PS6807 drive, and which players sit at it?"
impact: medium
filed_from: "[Psikyo SH-2 boards](https://github.com/Tower-of-Power/topemu/issues/5306)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6534 — PS4 monitors and seats

## Question

Which monitor does each head of PS6807 drive, and which players sit at it?

## Why it matters

With the heads exchanged, each player looks at the other pair's screen. A view of one screen
then shows the wrong one, and the sound comes from the wrong side.

## What the references say

Single-source. D:534–557 calls the screen of head 0 the left one and that of head 1 the right
one. D:323–332,339–348,423–432 writes screen 1 or 2 next to each coin and service contact, and
D:375 calls players 3 and 4 the controls of the second screen. Those are names and comments. No
photo, manual or harness of a cabinet is cited for them.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware
answer is unknown.

## How it could be settled

Follow the two video plugs of a board to the monitors of an original cabinet, or find the
wiring page of an operator manual. Close the contacts of one player and note the screen that
answers and its side. A photo of a running cabinet with the panels in view is enough for the
second part.

## Current implementation choice

Head 0 is the left screen and head 1 the right one. Players 1 and 2, coins 1 and 2 and service
switch 1 belong to the left one. Players 3 and 4, coins 3 and 4 and service switch 2 belong to
the right one. A Mahjong cabinet has one panel for each screen, in the same order. The board
itself ties no contact to a head. Only the program and the place of the monitors do.
