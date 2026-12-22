---
system: nes
component: "Family Trainer"
question: "How long do column levels take to settle after a row select change?"
impact: medium
impact_note: fast matrix scans
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1173 — Family Trainer matrix settling

- System — `nes`
- Impact — low for slow scans, medium for closely spaced row reads
- Spec — [S-NES-PERIPH](../../crates/top-io/src/nes.rs), #849, M-NES epic #353

## Question

What settling delays and intermediate column levels follow OUT changes
on named Family Trainer revisions, especially for multiple selected rows?

## Why it matters

A read taken before a column settles can report a contact from the previous
selection, changing the result of a fast scan.

## What the references say

[NESdev's mat description](https://www.nesdev.org/wiki/Power_Pad#Family_Trainer_Mat)
mentions capacitance that may require about a millisecond between rows.
Pinned Mesen2 computes the active-low columns from the new selection as
soon as the OUT write reaches the device (spec note 8).

## How it could be settled

Record column and row voltages plus CPU readback following every row
selection transition with no, single and simultaneous contacts. Repeat
on both faces and named mat revisions.

## Current implementation choice

Apply the reference's immediate matrix readback at the scheduled OUT commit.
