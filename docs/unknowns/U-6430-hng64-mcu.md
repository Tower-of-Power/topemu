---
system: arcade
component: "Hyper Neo Geo 64 TLCS-870 program space"
question: "Which internal ROM addresses decode on PH40AN and CH40N parts and do all labels identify the same program?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6430 — Hyper Neo Geo 64 TLCS-870 program space

## Question

Which internal ROM addresses decode on PH40AN and CH40N parts and do all labels identify the same program?

## Why it matters

A single shared firmware dependency could conceal an inaccessible page or a mask variant.

## What the references say

P 232–240 reports interchangeability. M 2720–2747 places one 32 KiB image at 8000. T 100–104 exposes only the upper 16 KiB.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Check the exact package memory maps and authorized image hashes by PCB. On a programmable test device compare execution from both halves and observe reset and interrupt vectors.

## Current implementation choice

No driver yet. Preserve the complete verified image. Gate claims about the lower half and other masks on evidence.
