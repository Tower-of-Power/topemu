---
system: pce
component: "CD IRQ2"
question: "At what bus events do transfer-ready and transfer-done set or clear, and which register accesses have independent IRQ effects?"
impact: high
impact_note: "data-transfer and status handlers."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1661: CD IRQ ready, done and flag clearing

## Question

At what bus events do transfer-ready and transfer-done set or clear, and which register accesses have independent IRQ effects?

## Why it matters

The BIOS and games can use IRQ2 or poll bus signals. The mask and pending bits can diverge during ACK, reset and abort.

## What the references say

Mesen2 refreshes its port flags on phase change and reset. Mednafen explicitly signals ready on sector delivery and done after the queue drains, and clears drive status flags on selection. Geargrafx and MAME use different D4 conventions. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Record IRQ2, status, mask, REQ and ACK across a synthetic one-sector read with slow host handshakes, mask changes and a drive reset.

## Current implementation choice

Follow the primary phase rule and subcode IRQ map in the CD contract.
