---
system: gb
component: "SIO link cable"
question: "Does writing `DIV` (`$FF04`) trigger a serial master clock edge across all models, what does a mid-transfer `SB` write do, and what is the hot-disconnect `SIN` pull-up decay across models?"
impact: low
impact_note: "Cycle-exact serial timing tests and hot-unplug detection at 524,288 Hz"
filed_from: "[Game Boy link, pair, IR and printer spec](../../crates/top-core/src/gb/pair.rs) (issue #769) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2066 — SIO DIV-write clock glitch, mid-transfer SB writes and hot-disconnect pull-up decay

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy link, pair, IR and printer specification (`crates/top-core/src/gb/pair.rs`), R-LINK #769, M-GB epic #742

## Question

Does writing `DIV` (`$FF04`) while the selected serial divider tap bit is high advance the serial master-clock flip-flop identically across DMG, MGB, CGB and AGB silicon, what does writing `SB` (`$FF01`) mid-transfer do to the bit already on `SOUT` and remaining bits, and what is the physical `SIN` pull-up rise time across console revisions when a link cable is unplugged mid-byte?

## Why it matters

Cycle-exact serial timing tests and games that reset `DIV` near a serial transfer can shift the serial clock phase by half a bit; hot-unplug behaviour at 524,288 Hz affects cable-loss detection routines.

## What the references say

SameBoy couples the serial master-clock flip-flop directly to falling edges of the 16-bit internal divider (`Core/timing.c:271–281`, `Core/memory.c:1583–1590`) and overwrites `SB` directly on CPU writes (`Core/memory.c:1441–1447`). Gambatte aligns serial completion to the cycle counter without a `DIV`-write glitch (`libgambatte/src/gambatte-memory.cpp:192–196,812–815`). mGBA schedules an independent SIO event timer (`src/gb/sio.c:89–100`). ares wraps the low 9 bits of `DIV` at 8,192 Hz only (`ares/gb/cpu/timing.cpp:20–51`). Pan Docs reports a ~20 µs pull-up decay on `SIN` when unplugging mid-byte, noting it was measured only on a single CGB rev E (`src/Serial_Data_Transfer_(Link_Cable).md:91–94`). Single-source (SameBoy) for the divider glitch; single-specimen hardware note for disconnect decay.

## How it could be settled

A hardware test ROM that writes `DIV` at every phase offset during an active internal-clock transfer and captures `SCK` and `SB` across DMG, MGB, CGB and AGB, plus oscilloscope captures of `SIN` during hot cable removal across console models.

## Current implementation choice

SameBoy's `DIV`-coupled falling-edge model and direct `SB` write semantics per `crates/top-core/src/gb/pair.rs` §1.2–§1.3, with immediate pull-up (`SIN = 1`) on cable disconnect (§2.3).
