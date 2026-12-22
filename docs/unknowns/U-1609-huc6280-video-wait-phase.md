---
system: pce
component: "HuC6280 CPU"
question: "What is the exact master-clock phase and duration of VDC/VCE WAIT, including block transfers and VRAM contention?"
impact: high
impact_note: "VDC/VCE streaming and IRQ phase."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1609 — HuC6280 video wait phase

## Question

What is the exact master-clock phase and duration of VDC/VCE WAIT, including block transfers and VRAM contention?

## Why it matters

Video accesses stall CPU time and alter interrupt acceptance. Block streaming to/from video can accumulate a large timing difference.

## What the references say

MacDonald reports an extra cycle on video accesses and an external WAIT path (hardware observations). Mesen2 uses one speed-scaled fixed cycle and additional contention progress in three-master-clock quanta. Geargrafx charges an extra fixed cycle for VDC block access (reference divergence).

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Capture ordinary and block reads/writes to VCE, VDC status and VDC data plus direct ST strobes with both CPU speeds. Repeat during active fetch and blanking with a queued VRAM access. Record bus strobe, WAIT and IRQ phases.

## Current implementation choice

Use note 12's fixed wait and delegate contention to the video device.
