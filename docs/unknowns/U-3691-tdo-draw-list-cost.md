---
system: tdo
component: "Draw list, 3DO execution policy"
question: "What does a 3DO field cost under `Tapped` with the CEL draw list on, against `Play`?"
impact: medium
impact_note: "decides whether the higher internal CEL resolution can be offered at full speed on the reference hosts"
filed_from: "[ADR-0044](../adr/0044-draw-list-enhancement-contract.md) (issues #907, #175)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3691 — Cost of the CEL draw list on the 3DO

## Question

The 3DO board emits one `Quad` and one `Dot` record per CEL pixel write when
a presentation observer subscribes to the draw list
(`crates/top-machine-tdo/src/machine.rs`, `commit_cel_beat`). Before each beat
it makes one passive read of the CEL engine
(`Madam::cel_draw_sample`, `crates/top-madam/src/cel.rs`).

Two numbers are not known:

1. The frame cost of a CEL-heavy field under `Tapped` with the list on,
   against the same field under `Play`.
2. The cost of the software rasterizer of `top-enhance` at scales 2 and 4 on
   that field.

## Why it matters

The 3DO is already one of the slower systems. If the list costs more than
the headroom, the option stays but the default advice is a GPU rasterizer
fed the same list (ADR-0044 §6).

## What the references say

Nothing: the list is this project's own design.

## How to answer

Run the 3DO speed benchmark of the speed thread once under `Play` and once
under `Tapped` with a draw-list observer, same content, and record
instructions per frame for both. Nothing was compiled or measured when the
list merged (code rush of 2026-12-23).
