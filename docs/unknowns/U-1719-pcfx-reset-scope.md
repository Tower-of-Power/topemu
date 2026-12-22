---
system: pcfx
component: reset
question: "What does a reset clear?"
impact: low
filed_from: "[PC-FX board specification](../../crates/top-core/src/pcfx/board.rs) (S-FX-SYS #649) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1719 — What does a reset clear

- System — `pcfx`
- Impact — low
- Source keys and contract — [PC-FX board specification](../../crates/top-core/src/pcfx/board.rs), S-FX-SYS #649, M-PCFX epic #856

## Question

Does the reset button keep DRAM contents, and are the K-port registers cleared by it?

## Why it matters

A program that looks for its own data after a reset, or has a transfer in flight, would differ.

## What the references say

- The pinned reference treats reset and power-on alike for DRAM (all zero) and leaves K-port state alone on reset (`single-source (Mednafen)`).

## How it could be settled

Write a pattern to DRAM, press reset and read it back from a program that loads before clearing memory.

## Current implementation choice

Follow the reference.
