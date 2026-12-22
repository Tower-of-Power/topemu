---
system: jaguar
component: "Tom raster"
question: "What are the exact edge rules for VDE, VI, HDB2 and odd fields?"
impact: high
impact_note: "correlate field/halfline counters, IRQs, RGB and sync on NTSC and PAL."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2839 — Tom raster edge cases

- System — `jaguar`
- Impact — high
- Source and contract — [Tom OP and video](../../crates/top-tom/src/op.rs)

## Question

What are the exact edge rules for VDE, VI, HDB2 and odd fields, including writes to HP, VP, HC, VC and VMODE?

## What the references say

The OP spec documents the programmable halfline counters. The reference differs in its field interval, VI zero suppression and VDE handling.

## Current implementation choice

Run the programmed counters while VIDEN is set. Compare VI at halfline start, exchange banks at distinct HDB compares, and gate passes with VDB and VDE. Treat test-counter pokes and pauses as incomplete capture. Draw blank beyond the end of the line-buffer data.

## How it could be settled

Correlate counters, digital RGB, video interrupt, OP fetches and sync on both video standards. Vary compare equality, illegal compares, counter writes, and the first and last halfline of odd fields.
