---
system: pcfx
component: "K-port"
question: "How do the K-port status bits, END, transfer time and mouse buttons behave?"
impact: medium
filed_from: "[PC-FX board specification](../../crates/top-core/src/pcfx/board.rs) (S-FX-SYS #649) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1715 — How do the K-port status bits, END, transfer time and mouse buttons behave

- System — `pcfx`
- Impact — medium
- Source keys and contract — [PC-FX board specification](../../crates/top-core/src/pcfx/board.rs), S-FX-SYS #649, M-PCFX epic #856

## Question

Do status bits 2..0 read back the control bits, does reading the high data half clear END, how long does a transfer take, and which mouse button is bit 16?

## Why it matters

Polling loops and mouse games depend on these.

## What the references say

- The pinned reference reads only END in the status, clears END on a low-half read only, completes after 1536 master clocks and puts the left button on bit 16.
- The NEC manuals define status bits END, IOS, MOD and TRG (initially IOS = 1, MOD = 1), say a read or write of either data half clears END, and allow control writes only while TRG and END are 0 (`official`).
- PC-FX_Info describes a latch pulse and 32 clocks of about 3 microseconds each, about 100 microseconds, reports that older consoles sometimes miss a trigger, and lists the mouse buttons the other way round.

## How it could be settled

Poll the status through a transfer on a console, timing it, then read the halves in both orders and press one mouse button at a time.

## Current implementation choice

Follow the reference: status is END only, control resets to 0, bit 16 is the left button.
