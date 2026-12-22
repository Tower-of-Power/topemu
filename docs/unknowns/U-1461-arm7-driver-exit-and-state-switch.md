---
system: a2600
component: "ARM7TDMI / Harmony driver"
question: "How does custom ARM code hand control back to the resident driver (BX to an ARM-state address, LR value), and does the driver use exceptions, so that a native driver model is equivalent to running the real one?"
impact: medium
impact_note: "every ARM call crosses this boundary."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1461 — Entry, exit and exceptions between custom code and the resident driver

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/harmony.rs`), M-A26 epic #317, issue #416

## Question

How does custom ARM code hand control back to the resident driver (BX to an ARM-state address, LR value), and does the driver use exceptions, so that a native driver model is equivalent to running the real one?

## Why it matters

Both references end a run at the first BX to an even address and model the driver natively. If the real driver runs code on return (clean-up, audio update, bus resynchronisation) that adds time or state, the native model misses it.

## What the references say

Stella d3b63f6 `Thumbulator.cxx:1581-1827` ends the run on a BX to an even address after trapping the four CDF helper entries; Gopher2600 ad4c8d5 `arm.go` does the same with its `ARMinterrupt` hook (`cdf.go:604-690`). Neither executes ARM-state code. Single-source structure, consensus on behaviour; no reference reads the driver.

## How it could be settled

Disassemble a shipped driver from a private image (SHA-1 only, no bytes in the repo) with an ARM-state decoder, or capture a Melody run. The ARM header already specifies the ARM state, so the check needs only the decoder, not the emulator.

## Current implementation choice

Native driver, interpreted custom code (`harmony.rs` contract).
