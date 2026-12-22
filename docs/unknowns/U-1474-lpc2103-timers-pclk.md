---
system: a2600
component: "LPC2103 timers"
question: "Which timer registers beyond the counter and control registers does cartridge code use, which PCLK divider is in force, and how does it detect the TV standard with the timer?"
impact: medium
impact_note: "cartridges that adapt to PAL or NTSC read the timer."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1474 — Timer registers, PCLK divider and TV standard detection

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/lpc2103.rs`), M-A26 epic #317, issue #416

## Question

Which timer registers beyond the counter and control registers does cartridge code use, which PCLK divider is in force, and how does it detect the TV standard with the timer?

## Why it matters

Both references run the timer at the core clock, while the APB divider resets to one quarter. A divider change moves every timing derived from it.

## What the references say

Stella d3b63f6 `Thumbulator.hxx:279`, `Thumbulator.cxx:231-246,729-745` (timer 1 and timer 0 emulated); Gopher2600 ad4c8d5 `arm.go:566-587`, `architecture.go:197-205`. Single-source each; the APBDIV reset value is official (recalled from UM10161).

## How it could be settled

Disassemble a shipped CDFJ driver and a title that detects the standard; read APBDIV on a board.

## Current implementation choice

Timer at the core clock, advanced by the exact ARM clock account.
