---
system: a5200
component: 5200 cartridge evidence by dump
question: "Which ambiguous 16 KiB and 40 KiB payloads map to which PCB or dump order, and which revisions have independently established controller options, overlays and board/BIOS compatibility?"
impact: medium
impact_note: "ambiguous 16 KiB dumps need a manual choice"
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs) and [cartridge](../../crates/top-cart/src/a5200/mod.rs) specifications (#466)"
---
# U-1954 — 5200 cartridge evidence by dump

## Question

Which ambiguous 16 KiB and 40 KiB payloads map to which PCB or dump order, and which
revisions have independently established controller options, overlays and board/BIOS
compatibility?

## Why it matters

A wrong automatic choice can mis-map code, give a misleading hardware restriction or
substitute controls for the user's selection.

## What the references say

The No-Intro payload inventory provides measured SHA-1 and length. MAME at 83e7f7b
(`hash/a5200.xml`) supplies exact-hash evidence for a subset. Altirra 4.40
(`src/Altirra/source/cartdetect.cpp:659-775`) ranks 16 KiB candidates. The original game
manuals and known BIOS notes support some title-level facts. None of those sources
settles all prototype and alternate dumps.

## How it could be settled

Match physical PCB wiring and board/BIOS run logs to exact payload SHA-1 values.
Preserve manuals or label photographs as external sources and record key-to-label facts
in the catalogue.

## Current implementation choice

Leave unresolved facts explicit. Use a valid CART header or mapper override when
available, keep ambiguous results typed and leave unknown product controls and overlays
to user selection.
