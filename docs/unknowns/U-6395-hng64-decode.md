---
system: arcade
component: "Hyper Neo Geo 64 RAM and cartridge address lines"
question: "Which high address bits select distinct RAM and what do unpopulated DG1 and DG2 sockets return?"
impact: medium
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6395 — Hyper Neo Geo 64 RAM and cartridge address lines

## Question

Which high address bits select distinct RAM and what do unpopulated DG1 and DG2 sockets return?

## Why it matters

A logical aperture may contain mirrors or holes. DMA and CPU probes can observe different results.

## What the references say

P 175–186, 450–471 gives package populations. M 1231–1232, 2772–2830, 3038–3117 gives larger logical windows for some regions.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Use address-tagged test sockets and walking high bits in RAM. Compare cached, uncached and DMA reads across population boundaries with different preceding bus data.

## Current implementation choice

No driver yet. Keep physical populations and logical region extents separate. Recipe fill is an assembly convention.
