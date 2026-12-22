---
system: gb
component: "JOYP line settling and STOP wake"
question: "How do the input filter and select lines settle on each revision, and how do asynchronous key transitions interact with STOP wake and IF?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2044 — JOYP line settling and STOP wake

- System — `gb`
- Impact — medium
- Source keys and contract — R-SYS #761, M-GB #742

## Question

How do the input filter and select lines settle on each revision, and how do asynchronous key transitions interact with STOP wake and IF?

## Why it matters

Programs often insert repeated P1 reads before using the result. Homebrew that sleeps in STOP needs a reproducible wake level and request edge.

## What the references say

[R-SYS joypad](../../crates/top-core/src/gb/joypad.rs) notes 1–4 cite Pan Docs for the matrix and settling warning. SameBoy uses separate DMG and MGB select delays and immediate settling on CGB and SGB (single-source (SameBoy)). mGBA computes the falling edges from the polled matrix. The SM83 STOP path and the IME-dependent corner are tracked in U-2000.

## How it could be settled

Use a repeatable electrical input driven relative to P14/P15 changes. Sample all four sense lines and the request at staggered offsets, including row changes with held keys, two selected rows and STOP with masked IE.

## Current implementation choice

Use deterministic digital input and the SameBoy select-delay baseline. The falling-line event sets IF and the live sensed level supplies W to the CPU.
