---
system: pce
component: "HuC6280 CPU"
question: "Which sample qualifies timer, IRQ1 and IRQ2 when the source or its mask changes on a terminal bus cycle or during a wait?"
impact: high
impact_note: "late interrupt acceptance and acknowledgement."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1606 — HuC6280 late irq sampling

## Question

Which sample qualifies timer, IRQ1 and IRQ2 when the source or its mask changes on a terminal bus cycle or during a wait?

## Why it matters

Late acknowledgement can either allow a handler entry or suppress one. The choice affects VDC and timer-driven software.

## What the references say

Hudson HB-12 describes final bus-cycle sampling (official). Mesen2 samples before each nominal access, takes an extra sample after a video write, and rechecks timer eligibility at retirement but retains sampled external requests (single-source). ares uses a designated last-cycle sample and models IRQ2 as inactive on its board path (reference divergence).

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Time asserted timer and external requests to paired CLI/SEI/PLP/RTI cases, a VDC status read, an IRQ mask write and a timer acknowledge. Sweep the assertion/deassertion and WAIT edges relative to the final bus strobe.

## Current implementation choice

Use the sample, priority and timer recheck in notes 8 and 12.
