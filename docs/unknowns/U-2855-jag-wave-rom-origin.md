---
system: jaguar
component: "Jerry: wave ROM"
question: "Do `NTRI`, `NOISE` and the one `CHIRP16` outlier have a generator, and does every console carry the same ROM?"
impact: low
impact_note: "the ROM is a user-supplied role"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2855 — Wave ROM: undefined tables and revisions

- System — `jaguar`
- Impact — low — the ROM is a user-supplied role
- Source keys and contract — `crates/top-jerry/src/lib.rs`

## Question

Do `NTRI`, `NOISE` and the one `CHIRP16` outlier have a generator, and does every console carry the same ROM?

## Why it matters

A generator would remove a firmware requirement.

## What the references say

Six tables follow formulas (see `crates/top-jerry/src/lib.rs` note 35). One dump is known (SHA-1 `58117e11fd6478c521fbd3fdbe157f39567552f0`), used by MAME and built into Virtual Jaguar.

## How it could be settled

Dump the window from consoles of several revisions and compare hashes.

## Current implementation choice

Require the known dump by hash.
