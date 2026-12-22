---
system: jaguar
component: "External arbitration"
question: "What are the request, grant and release delays for a real external master contending with Tom or Jerry?"
impact: low
impact_note: "accurate handoff to future external board masters."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2816 — External master daisy-chain timing

- System — `jaguar`
- Impact — low
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), S-JAG-BUS #541

## Question

What are the request, grant and release delays for a real external master contending with
Tom or Jerry?

## Why it matters

This affects accurate handoff to future external board masters.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 8 and 122 documents the
external priority slot and bus pins (official). The current emulator comparison does not
expose a matching pin-level trace.

## How it could be settled

Connect a synthetic requester and trace BR, BG and BGACK against XPCLK during idle, active
and competing transfers.

## Current implementation choice

Reserve the top priority for a board-supplied requester using the standard bus arbitration
boundary.
