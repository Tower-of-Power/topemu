---
system: a2600
component: "LPC2103 MAM"
question: "What are MAMTIM, the flash cycles FC at 70 MHz, the power-on MAM mode and the next-line prefetch rule on Harmony and Melody?"
impact: high
impact_note: "the same program costs a different number of clocks under each choice."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1471 — MAM mode, flash cycles and next-line prefetch

- System — `a2600`
- Impact — high
- Source keys and contract — ARM specification (`crates/top-arm/src/lpc2103.rs`), M-A26 epic #317, issue #416

## Question

What are MAMTIM, the flash cycles FC at 70 MHz, the power-on MAM mode and the next-line prefetch rule on Harmony and Melody?

## Why it matters

The errata sheet suggests MAMTIM 3 above 40 MHz and warns that mode 2 can fail; the references use FC = 4 and start in mode 2 (Stella developer settings) or mode 1 (Gopher2600). Stella has no next-line prefetch for a single-bank part, Gopher2600 does.

## What the references say

NXP errata MAM.1, MAM.2 (official, opened). Stella d3b63f6 `Settings.cxx:351-354`, `Thumbulator.hxx:205-212`, `Thumbulator.cxx:2978-3010`; Gopher2600 ad4c8d5 `architecture.go:179`, `mam.go:66-75`, `cycles.go:92-124`. Single-source each; FC = 4 is consensus.

## How it could be settled

Time an instruction loop with MAMCR/MAMTIM set explicitly and compare with the driver's own setting, on a Melody with a Timer 1 readout.

## Current implementation choice

Mode 2 until the program writes MAMCR, FC = 4, next-line prefetch aborted by a data access (Gopher2600).

The cost model in `crates/top-arm/src/lpc2103.rs` (I-ARM1 #418) adds one reading of its own: only a flash data read interrupts the next-line prefetch; an SRAM or peripheral access does not.
