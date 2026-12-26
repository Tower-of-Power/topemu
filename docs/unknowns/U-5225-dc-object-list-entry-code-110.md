---
system: dc
component: "Holly region array"
question: "How does the CORE read an object-list entry whose top three bits are 110?"
impact: low
impact_note: "hand-built object lists only"
filed_from: "[Holly specification](../../crates/top-holly/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5225 — Object-list entry code 110

## Question

The documented entry kinds are triangle strip (`0xx`), triangle array (`100`), quad array (`101`) and block link (`111`). The code `110` is not described.

## Why it matters

The tile accelerator never emits it. A program that builds object lists itself could.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, object list section: lists four kinds (official).
- [R-03](../research/dc/pvr2.md#other-holly-questions) records that `refsw-offline` advances to the following word without drawing (`single-source`).

## How it could be settled

A hardware test with a hand-built object list.

## Current implementation choice

`ObjectEntry::parse` returns `ObjectEntry::Undocumented` with the raw word.
