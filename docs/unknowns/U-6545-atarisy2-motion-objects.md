---
system: arcade
component: "Atari System 2 motion objects"
question: "How many object cells fit in a line, and when does the hardware read the list?"
impact: medium
impact_note: "Flicker or missing objects in crowded scenes"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#64-motion-objects)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6545 — Atari System 2 motion objects

## Question

How many object cells fit in a line, and when does the hardware read the list?

## Why it matters

Flicker or missing objects in crowded scenes.

## What the references say

MAME draws every object in the list. It draws again every 64 lines and when the link of entry 0
changes, which it found necessary for the games. Other Atari boards of these years fill a line
buffer during the line before. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Put more and more cells in one line on a board and count the visible ones.

## Current implementation choice

The list is read for each line, just before that line, with no limit on the number of cells.
