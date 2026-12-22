---
system: jaguar
component: "Packed alignment and comparator modes"
question: "Which packed shifts misalign colour and how do expansion and comparison work outside their documented phrase formats?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2845 — Packed alignment and comparator modes

- System — `jaguar`
- Impact — medium
- Source and provisional contract — [Tom blitter specification](../../crates/top-tom/src/blitter.rs), #553

## Question

Which packed shifts misalign colour and how do expansion and comparison work outside their documented phrase formats?

## How it could be settled

Sweep every source/destination offset at 1/2/4bpp, then expand walking bits into each phrase format using distinct source, pattern and destination bytes.

## Current implementation choice

Use the pinned VJ alignment and compare rules in notes 7, 9 and 14.

The colour implementation rejects launches using reserved pixel sizes or
A2 increment encoding and reports them through the blitter diagnostic.
Other width encodings use the address formula in note 4.
