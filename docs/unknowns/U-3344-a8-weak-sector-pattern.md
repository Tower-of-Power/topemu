---
system: a8
component: "Bytes returned by a weak sector"
question: "What byte sequence does a weakly recorded region return?"
impact: low
impact_note: protections only require the data to change
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3344 — Bytes returned by a weak sector

- System — `a8`
- Impact — low — protections only require the data to change
- Source keys and contract — [media module](../../crates/top-sio/src/media.rs)

## Question

What byte sequence does a weakly recorded region return?

## Why it matters

A loader that compares two reads must see them differ; nothing should depend on the values.

## What the references say

Real media return noise. Altirra uses a deterministic shift register; Atari800 returns the stored bytes.

## How it could be settled

Capture repeated reads of a weak sector on hardware.

## Current implementation choice

The deterministic register in the crate root header ("Weak bytes"); the media module only marks where the weak region starts.
