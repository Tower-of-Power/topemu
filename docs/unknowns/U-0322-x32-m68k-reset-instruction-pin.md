---
system: 32x
component: "Cartridge adapter"
question: "Does either edge of a privileged 68000 RESET instruction reach adapter reset logic, and which state or outputs respond on each board revision?"
impact: medium
impact_note: "a wrong default injects a spurious VRES into both SH-2s, or misses an adapter reset"
---
# U-0322 — 68000 RESET instruction at the adapter

- System: `32x`
- Component: cartridge adapter
- Impact: medium — a wrong default injects a spurious VRES into both SH-2s, or misses an adapter reset

## Question

Does either edge of a privileged 68000 RESET instruction reach adapter reset logic, and which state or outputs respond on each board revision?

## Why it matters

The instruction can occur while both SH CPUs are running. Confusing its external pin with the front-panel button could inject a spurious VRES.

## What the references say

Our MD scheduler reports both pin edges through MdExt::reset_pin. That software hook establishes an observation point only. The [board reset spec](../../crates/top-core/src/x32/mod.rs) and U-0205 describe other reset sources. The adapter response to this instruction is unknown.

## How it could be settled

Execute RESET from work RAM with both SH CPUs logging COMM, interrupt and retention sentinels. Capture reset pins and cartridge strobes on named early and corrected boards. Repeat with button reset as a control.

## Current implementation choice

Inspect records both originating 68000 RESET instruction pin transitions. A strict 32X run identifies this unknown when the pin changes. Adapter-side propagation remains unresolved.
