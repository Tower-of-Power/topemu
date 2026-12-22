---
system: 32x
component: "Scheduling cost"
question: "How often does M need a result from X, and what does resolution cost?"
impact: high
impact_note: thread qualification
---
# U-0321 — MD accesses requiring a reply from the 32X owner

- System: `32x`
- Component: Scheduling cost (serial resolver)
- Impact: **high** — input to the thread decision of ADR-0010
- Source keys: see *What the references say*. This is a measurement question about our own composition, not a hardware claim.

## Question

On pinned cartridge workloads, how many serial boundary resolutions need an X-owned result before an M master can continue, and what does resolving them cost per frame?

## Why it matters

Equal join rates can hide different costs. A synchronous status read, a deferred wait release and a buffered output require different work. Future worker-owned register accesses may require another round trip.

## What the references say

The r2 review §2.4 identifies this as an unmeasured composition cost. Its plain MD device-access count is workload evidence only. The 32X workload distribution is unknown. This supplements the overlap and grant-length questions [U-0310](U-0310-island-overlap.md) and [U-0311](U-0311-cartridge-grant-length.md).

## How it could be settled

Follow the serial measurement plan. Count requests, immediate results, posted operations and deferred replies per resource and initiator at their actual edges. Attribute resolver work separately from private execution. Calibrate timing outside the deterministic core; report counts and costs per frame on the reference and in-band hosts. A future prototype must measure any extra handoff its borrow strategy requires.

## Current implementation choice

Build the serial resolver first. The same caller stops both islands and invokes the resource owner. Transport cost is a separate model input.
