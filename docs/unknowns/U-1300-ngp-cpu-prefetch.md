# U-1300 — TLCS-900/H queue refill

## Question

Which states overlap instruction fetch, data beats and redirects?

## Why it matters

Missing a speculative fetch changes timing and can expose a newly written opcode too early.

## What the references say

Official CPU900H pp.1–2,30–38 give capacity, beat timing and conditional target fetch. Appendix B gives totals. ares [8] refills with spare clocks and MAME [10] eagerly reads ahead. Neither establishes the internal schedule, including MULA read order.

Numbers refer to the [CPU spec and pinned references](../../crates/top-tlcs900/src/lib.rs).

## How it could be settled

Trace code and data selects for aligned and odd loops containing NOP, MULA, a taken branch and stores into the next four code bytes. Sweep waits and compare old versus new instruction execution.

## Current implementation choice

Spec only. Use §8 to place internal states and offer ares-style word/byte refill. This is a reproducible ordering convention. Treat any physical trace comparison as provisional.
