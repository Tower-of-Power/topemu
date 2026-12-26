---
system: arcade
component: "CPS-2 OBJ evaluation"
question: "What do the auxiliary OBJ words control, and which records or cells survive wrap, overlap and overload?"
impact: high
impact_note: "Sprite visibility and priority"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5651 — CPS-2 OBJ evaluation

## Question

What do the auxiliary OBJ words control, and which records or cells survive wrap, overlap
and overload?

## Why it matters

A flipped group spanning code F can select a different tile. A hidden object can suppress
another, and a full list can exhaust line time.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[D 765–770, 822–899, 931–1125] leaves three output words unexplained. [V 431–434] reports a
hardware check of the display base. [J 190–201, 254–258] uses bits in CPU decode. [S 83–92,
130–160] and [M 42–66] differ from [D] on flipped carry and threshold width. [R 910–937] and
[P 64–74] explain MAME's overlap result only.

## How it could be settled

Vary one output word at a time while watching selects and display. Use distinct colours at
0020 and 0030, flip a two-wide group from 002F, overlap two records in both orders, and
sweep thresholds 7 and 8. Increase cells on one line and exercise record 1023.

## Current implementation choice

Proposed for the first driver. Retain all words, use the fixed windows and MAME comparison
rules of §6. Bound list reads to 8 KiB. Impose no additional guessed per-line cap.
