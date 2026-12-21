<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2857 — DSP interrupt 0 written while the DSP is stopped

- System — `jaguar`
- Impact — medium — one known title depends on the reference choice
- Source keys and contract — `crates/top-jerry/src/lib.rs`

## Question

Does a `D_CTRL` bit 2 write latch while the DSP is stopped?

## Why it matters

A stale latch runs the old stop handler inside a newly loaded program.

## What the references say

Virtual Jaguar drops it, argued from a game that stops and reloads its DSP; the manual does not say.

## How it could be settled

A console ROM that writes bit 2 with the DSP stopped, then starts it with interrupt 0 enabled.

## Current implementation choice

Drop it (reference). The DSP core slice (#545) owns the latch.
