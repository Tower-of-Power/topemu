---
system: arcade
component: "NAOMI CLX2 memory"
question: "Which address bits select a bank and a page in the 16 MiB narrow VRAM view?"
impact: high
impact_note: "Texture uploads, framebuffer readback and TA lists"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5841 — NAOMI CLX2 memory

## Question

Which address bits select a bank and a page in the 16 MiB narrow VRAM view?

## Why it matters

With the wrong bank bit, a valid upload can overwrite a framebuffer or an
object list. A low-memory scene can pass while the upper half is unusable.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[V 21–34] keeps bit 22 as the bank selector and preserves the high page. [N
1313–1320,1532–1537] separates the two views in storage. [DC 138–158] only
covers 8 MiB.

## How it could be settled

Write distinct uncached words at narrow offsets 0, 4, 00400000, 00800000 and
00C00000. Read both views back in both directions. Repeat using direct DMA and
each CLX2 with broadcast off. Compare the locations of the sentinels.

## Current implementation choice

No NAOMI driver exists at filing. Prefer one backing store per CLX2 with two 8
MiB pages for comparison. Keep page selection independent of capacity.
