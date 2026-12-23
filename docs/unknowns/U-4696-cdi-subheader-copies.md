---
system: cdi
component: "disc interface"
question: "Which copy of the double-written subheader does the player use when the two copies differ?"
impact: low
impact_note: "only damaged or deliberately non-conforming sectors"
filed_from: "[CD-i sector format](../../crates/top-cdi/src/sector.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4696 — Subheader copies that differ

## Question

Which copy of the double-written subheader does the player use when the two copies differ?

## Why it matters

The subheader decides the form, the class and the channel of a sector. On a damaged disc, or
one mastered with differing copies on purpose, the choice changes which sectors reach the
audio decoder and the application.

## What the references say

*CD-i Full Functional Specification* (Green Book), chapter II, §4.5.1 says the four subheader
bytes are written twice for data integrity (official). The text read does not say how a player
uses the second copy. No datasheet of the disc interface chip is public.

## Current behaviour

`Subheader::copies` returns both copies and makes no choice. No caller exists yet.

## How to resolve

Play a crafted disc whose copies differ on a real player and observe which sectors are
delivered, or take the reference emulator's choice as the contract.
