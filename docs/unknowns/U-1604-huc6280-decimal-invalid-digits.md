---
system: pce
component: "HuC6280 CPU"
question: "Which invalid-nibble decimal results are visible on silicon, and what is the bus strobe of SBC's decimal cycle when entering with T set?"
impact: medium
impact_note: "decimal edge cases and bus effects."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1604 — HuC6280 decimal invalid digits

## Question

Which invalid-nibble decimal results are visible on silicon, and what is the bus strobe of SBC's decimal cycle when entering with T set?

## Why it matters

Invalid digits distinguish ALU formulas. A decimal-cycle dummy read can also trigger a mapped peripheral side effect.

## What the references say

Hudson HB-4 and HB-5 define decimal adjustment timing and give the four T-mode instructions (official). Mesen2 applies independent digit correction with a single interdigit carry or borrow, and uses an internal decimal SBC slot when entry T was set (single-source). ares adjusts a full binary sum for ADC and can differ with invalid digits. MAME redirects SBC to T memory, outside the manual's eligible set (reference divergence).

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Sweep ADC and SBC operand pairs for both C inputs with D set, storing result and P. Repeat with SET and a distinguishable X-addressed byte. Observe the next-PC read strobe during SBC with and without SET.

## Current implementation choice

Use note 6, including ordinary SBC data operation and T-dependent decimal cycle type.
