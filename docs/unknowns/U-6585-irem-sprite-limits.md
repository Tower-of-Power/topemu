---
system: arcade
component: "Irem M52 sprite list split and limits"
question: "How does the board divide the sprite list between screen halves, and how many sprites fit on a line?"
impact: medium
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6585 — Irem M52 sprite list split and limits

## Question

How does the board divide the sprite list between screen halves, and how many sprites fit on a line?

## Why it matters

Decides flicker and sprites that vanish at the middle of the screen.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `m52.cpp:524-620` (single-source) describes that each half of the list serves one half of the screen, and leaves the rule disabled. It gives no limit for a line.

## How it could be settled

Put numbered sprites from both halves of the list on every line of a board.

## Current implementation choice

Draw the whole list on the whole screen, without a limit for a line.
