---
system: pcfx
component: bus and backup
question: "What do gated, odd, byte-wide and unmapped accesses return?"
impact: low
filed_from: "[PC-FX board specification](../../crates/top-core/src/pcfx/board.rs) (S-FX-SYS #649) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1718 — What do gated, odd, byte-wide and unmapped accesses return

- System — `pcfx`
- Impact — low
- Source keys and contract — [PC-FX board specification](../../crates/top-core/src/pcfx/board.rs), S-FX-SYS #649, M-PCFX epic #856

## Question

Are backup reads gated, what do odd bytes of backup memory return, do byte accesses work through the data apertures, and what is on an unmapped read?

## Why it matters

A program that relies on any of these would differ from hardware.

## What the references say

- The pinned reference does not gate reads, returns FF for odd internal bytes but mirrors them on FX-BMP, ignores byte accesses to the apertures, and returns all ones for unmapped memory and 0 for unmapped ports (`single-source (Mednafen)`).
- The board manual says each gate bit permits both reads and writes (`official`).
- PCFXemu notes that a byte load through the `HuC6272` read aperture returns data on a console.

## How it could be settled

Probe each case on a console and record the values.

## Current implementation choice

Follow the reference.
