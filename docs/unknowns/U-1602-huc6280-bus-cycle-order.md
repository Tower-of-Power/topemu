---
system: pce
component: "HuC6280 CPU"
question: "Which slots fire real bus strobes on silicon in the HuC6280 instruction sequences where the references differ?"
impact: high
impact_note: "bus and interrupt side effects."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1602 — HuC6280 bus cycle order

## Question

Which slots fire real bus strobes on silicon in the HuC6280 instruction sequences where the references differ?

## Why it matters

A dummy read can hit I/O and clear IRQ. The ordering of operand fetches, stack transfers, data effects and waits can change guest-visible results.

## What the references say

The Hudson instruction summary provides nominal totals (official). Pinned Mesen2 and ares agree on many totals while differing in dummy placement, JSR, indirect JMP, RMW, T-mode access order, interrupt entry, block setup and block byte phases (reference divergence). SingleStepTests is Mesen-derived and gives no independent hardware evidence.

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Probe address, data, SYNC and read/write strobes. Capture both branch outcomes, representative NOPs, JSR, BRK, masked and unmasked IRQ, RMW, T-mode indirect ADC, decimal SBC, TST and a two-byte transfer with operands and saved stack slots distinguishable.

## Current implementation choice

Use the Mesen2 cycle sequences in notes 3–8 and the video timings in note 12.
