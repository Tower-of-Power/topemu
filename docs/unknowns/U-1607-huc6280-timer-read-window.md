---
system: pce
component: "HuC6280 CPU"
question: "What does the timer return just before and after underflow and immediately after stopping it?"
impact: high
impact_note: "timer polling and timing diagnostics."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1607 — HuC6280 timer read window

## Question

What does the timer return just before and after underflow and immediately after stopping it?

## Why it matters

Polling loops can observe a transient $7F or a retained count, and use that value to synchronize sound or events.

## What the references say

Hudson HB-20–22 defines the prescaler and cautions that a count read may be invalid near a change (official). MacDonald reports a frozen count on stop and no observed transient $7F. Geargrafx freezes on stop but models the same 15-tick read window as Mesen2. Mesen2 reloads on either enable transition (reference divergence).

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Capture timer reads across a calibrated tick boundary at both CPU speeds and repeat a stop while current count differs from the reload value. Acknowledge and read back IRQ status separately.

## Current implementation choice

Use the reference stop reload and 15-master-clock window from note 9.
