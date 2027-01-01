---
system: arcade
component: "PS6406B bank and mode registers"
question: "Are the list location, object capacity and fourth background programmable, and what do the spare control bits select?"
impact: medium
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6510 — PS6406B bank and mode registers

## Question

Are the list location, object capacity and fourth background programmable, and what do the
spare control bits select?

## Why it matters

Fixed bank assumptions can conceal valid tilemaps, flip modes or an object limit.

## What the references say

Single-source. V:11–30,48–78,95–108 proposes configurable allocation, a fourth layer,
flips and size bits. Hdr:104–113 and V:821–829 implement only part of that interpretation.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Place distinctive tiles and lists in adjacent banks. Move one candidate field at a time,
enable layer four alone and cross the nominal descriptor end. Check both axes and heights.

## Current implementation choice

No Psikyo driver yet. Retain raw registers and isolate the conventional allocation as a
comparison case.
