---
system: a2600
component: "LPC2103 SRAM"
question: "Does cartridge code observe the MAM.1 corruption (an SRAM write followed immediately by a read of the same location while the MAM is off or partial), and should the emulator model it?"
impact: low
impact_note: "the driver enables the MAM first in every known cartridge."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1473 — SRAM write then read after reset

- System — `a2600`
- Impact — low
- Source keys and contract — ARM specification (`crates/top-arm/src/lpc2103.rs`), M-A26 epic #317, issue #416

## Question

Does cartridge code observe the MAM.1 corruption (an SRAM write followed immediately by a read of the same location while the MAM is off or partial), and should the emulator model it?

## Why it matters

A stack push followed by a pop is the example the errata gives. If an early boot path of a driver runs before the MAM is enabled, modelling it would change results; neither reference models it.

## What the references say

NXP LPC2103 errata MAM.1 (official, opened). No reference models it.

## How it could be settled

Read the early boot path of a shipped driver to see whether it touches RAM before MAMCR.

## Current implementation choice

Not modelled.
