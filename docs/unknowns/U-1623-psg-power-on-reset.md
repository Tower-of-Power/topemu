---
system: pce
component: "HuC6280 PSG"
question: "What do wave RAM, the wave addresses, the DDA latches and the registers hold at power-on, and which of them does the reset pin clear?"
impact: low
impact_note: only software that reads nothing and assumes state
filed_from: "[HuC6280 PSG specification](../../crates/top-hucpsg/src/lib.rs) (S-PCE-PSG #477) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1623 — HuC6280 PSG power-on contents and warm reset

- System — `pce`
- Impact — low — only software that reads nothing and assumes state
- Source keys and contract — [HuC6280 PSG
  specification](../../crates/top-hucpsg/src/lib.rs), #477

## Question

What do wave RAM, the wave addresses, the DDA latches and the registers hold
at power-on, and which of them does the reset pin clear?

## Why it matters

Software that enables a channel before loading wave RAM hears the power-on
contents.

## What the references say

- Mesen2 and Mednafen start at zero with LFSR state 1.
- MacDonald: reset sets the LFSR to 1 (hw-measured).
- The MiSTer RTL clears registers on reset and leaves wave RAM and addresses
  (single-source).
- The vendor manual is silent.

## How it could be settled

Read back wave RAM by playing it after a cold start and after a warm reset on
hardware.

## Current implementation choice

All zero except LFSR 1 and noise counter 1. The board treats a reset as
power-on until a reset path is specified.
