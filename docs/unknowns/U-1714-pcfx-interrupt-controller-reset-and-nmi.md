---
system: pcfx
component: interrupt controller
question: "What are the interrupt controller reset values, and how does the address-error NMI behave?"
impact: low
filed_from: "[PC-FX board specification](../../crates/top-core/src/pcfx/board.rs) (S-FX-SYS #649) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1714 — What are the interrupt controller reset values, and how does the address-error NMI behave

- System — `pcfx`
- Impact — low
- Source keys and contract — [PC-FX board specification](../../crates/top-core/src/pcfx/board.rs), S-FX-SYS #649, M-PCFX epic #856

## Question

What do IMR, ILR0 and ILR1 read after reset, is the level write really locked unless all sources are masked, and when does the address-error `NMI` fire?

## Why it matters

Software that reads the registers before writing them, or relies on default levels, would differ. A misaligned access would raise an `NMI` on hardware.

## What the references say

- The pinned reference resets IMR to FFFF and both level registers to 0, drops level writes unless IMR is exactly 007F, and does not model the address error (`single-source (Mednafen)`).
- The NEC manuals say all causes are masked after reset, give default levels 7, 6, 5, 4, 3, 2, 1 for the seven sources (ILR0 = 0977, ILR1 = 0053), require all sources masked for level changes, and latch an address-error status cleared by a write to port E00 (`official`).

## How it could be settled

Dump the four registers right after reset on a console with a program loaded before the BIOS touches them, and perform one misaligned load.

## Current implementation choice

Follow the reference: no address-error status, no `NMI`.
