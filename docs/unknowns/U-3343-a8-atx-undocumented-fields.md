---
system: a8
component: "ATX status bits and header fields without a public definition"
question: "What do sector status bits 6 and 7 and the unused header fields mean, and does the angle unit change on MFM tracks?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3343 — ATX status bits and header fields without a public definition

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

- System — `a8`
- Impact — medium — protected disks
- Source keys and contract — media module

## Question

What do sector status bits 6 and 7 and the unused header fields mean, and does the angle unit change on MFM tracks?

## Why it matters

A protection could depend on information the parser drops.

## What the references say

The format has no official public specification. Altirra forces bits 6 and 7 and uses 26042 units for every track; Atari800 complements the whole byte and uses the same unit.

## How it could be settled

Obtain the format author's document, or compare drive captures of one disk with its ATX.

## Current implementation choice

Altirra's reading.
