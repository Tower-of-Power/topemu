---
system: a2600
component: cartridge
question: "Which 6 KiB headerless images have enough provenance to synthesize a header, and how much leader/gap variation can real firmware decode?"
impact: high
impact_note: "A plausible header can load the wrong entry point or wrong multiload slot."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1447 — Supercharger bare payload and transport

- System — `a2600`
- Impact — high
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Which 6 KiB headerless images have enough provenance to synthesize a header, and how much leader/gap variation can real firmware decode?

## Why it matters

A plausible header can load the wrong entry point or wrong multiload slot.

## What the references say

Stella d3b63f6 synthesizes a header for a bare payload (src/emucore/CartAR.cxx:40–54), but its header is an emulator convenience. MAME c94e98d provides the single-load waveform only (src/lib/formats/a26_cas.cpp:105–166). The three downloaded sets supplied complete checked .a26 records for the AR titles. Medium confidence for the waveform baseline; low for unverified bare media.

## How it could be settled

Check annotated preservation dumps and play the synthesized streams through each real BIOS with several documented boundary timings.

## Current implementation choice

Only synthesize complete validated blocks or a bare payload with an independently established header. Keep duplicate load IDs selectable by position.
