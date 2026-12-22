---
system: lynx
component: "Suzy sprite source decode"
question: "Does the last-bit drop apply equally to packet headers, literal indices and RLE indices at all four depths and page phases?"
impact: medium
impact_note: "Final-byte truncation and malformed packet edges"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2234 — Final-byte truncation and malformed packet edges

- System — `lynx`
- Impact — medium
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Does the last-bit drop apply equally to packet headers, literal indices and RLE indices at all four depths and page phases?

## Why it matters

Unpadded or deliberately truncated source data can change the final pen or the next source read.

## What the references say

The period sprite document advises padding fields that end on the final bit. Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:2339–2355,2383–2440,3337–3381) refuses a field of width at least the number of bits remaining and treats a zero packed header as a row terminator.

## How it could be settled

End each field kind exactly one bit before, on and after the final bit at each depth. Include zero headers, one-pen literal packets and source records crossing a DRAM page.

## Current implementation choice

Use the strict remaining-bits test for every field. Do not fetch through the record end to complete a truncated field.
