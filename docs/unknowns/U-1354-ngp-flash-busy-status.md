# U-1354 — Flash busy status

## Question

What are the busy/status waveforms and durations for program and each erase size, including whole-chip erase, protected writes, competing writes, suspend/resume and failed writes?

## Why it matters

Immediate completion hides status-dependent failures. Incorrect busy duration can change watchdog behavior or make guest code execute status bytes as instructions.

## What the references say

[The flash spec](../../crates/top-cart/src/ngp/mod.rs) cites the NGPC Dev Wiki’s one-cartridge timing report and DQ5/reset observations. It distinguishes these from the Toshiba commodity datasheet and the immediate-completion emulator baselines. No reference settles the full retail timing and status matrix.

## How it could be settled

Use a RAM-resident probe with IRQs masked and timestamp each bus response with an external analyzer. Measure across identified chips, normal and protected blocks, and interrupted operations. Record board and firmware hashes and watchdog servicing separately.

## Current implementation choice

Use measured behavior within its supported scope. Use the ares completion model for unresolved profiles or operations and represent any scheduled duration in emulated time.
