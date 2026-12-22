---
system: md / pbc
component: "Readback at the FM ports"
question: "Which MD revisions or external adapters drive the data bus on reads at $F0–$F3? Software FM detection depends on readback."
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0504 — Readback at the FM ports

## Question and impact

Which MD revisions or external adapters drive the data bus on reads at $F0–$F3? Software FM detection depends on readback.

## What the references say

[MacDonald §3](https://www.smspower.org/uploads/Development/smstech-20021112.txt) reports $FF on unclaimed ports with the PBC. The [external FM discussion](https://gendev.spritesmind.net/forum/viewtopic.php?t=1712) reports board-dependent results (single-source).

## How it could be settled

Compare readback and bus drive on named MD1 and MD2 revisions, first with a stock PBC, then with a known FM adapter. Vary preceding bus data and I/O enable.

## Current implementation choice

Use $FF on stock unclaimed reads and ignore writes.
