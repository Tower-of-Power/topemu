---
system: a8
component: "Silence before and after a CAS tape"
question: "Should the first data block get a minimum leader, and how long is the tail?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3345 — Silence before and after a CAS tape

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

- System — `a8`
- Impact — low — tapes with short first gaps
- Source keys and contract — media module

## Question

Should the first data block get a minimum leader, and how long is the tail?

## Why it matters

The OS needs mark tone while the motor starts; a short leader makes the boot fail.

## What the references say

Altirra forces 10 s before the first data chunk and appends 2 s. Atari800 uses the file's gaps only.

## How it could be settled

Boot tapes with a short first gap on hardware.

## Current implementation choice

Altirra's 10 s and 2 s.
