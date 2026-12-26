---
system: ngp
component: "Flash busy status"
question: "What are the per-profile poll bits and deadlines for successful and failed operations?"
impact: medium
impact_note: affects save completion, instruction fetches and watchdog interaction
---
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

The ares completion model is the baseline until a timed profile is specified. Use measured behavior within its supported scope and represent any scheduled duration in emulated time.

Implemented in CART1 (#335): `Timing::IMMEDIATE` is the board default, and `Timing::MEASURED_16M` carries the three reported durations for 16 Mbit chips only. Other operations stay immediate. Status while busy is DQ7 complement and a DQ6 toggle per read, with DQ5 never set. A timed program that wants a zero-to-one transition takes the ordinary program time and leaves old AND data. Until #4286 it stalled without a deadline until an `$F0` write. [U-1323](U-1323-ngp-flash-one-over-zero.md) holds the evidence. Completion is applied at its deadline tick after that tick's samples, so a poll at the deadline still sees status.
