---
system: 32x
component: "SH-2 interrupts (IRL)"
question: "Does the 32X use the SH-2's external-vector mode (IVECF, vector on D7-D0) at all, or only auto-vectors?"
impact: low
impact_note: "no known 32X software uses it"
---
# U-0031 — Whether the 32X wires SH-2 external-vector mode

- System: `32x`
- Component: SH-2 interrupts (IRL)
- Impact: **low** — no known 32X software uses it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does the 32X use the SH-2's external-vector mode (IVECF, vector on D7-D0) at all, or only auto-vectors?

## Why it matters

External-vector mode exists on the chip. 32X text speaks only of auto-vectors plus the mis-recognition rule. If the pins are wired, an emulator that hard-wires auto-vector behaviour would mis-handle diagnostic or homebrew hardware tests.

## What the references say

- **docs/research/sh2-deep-dive.md, §4.2 and §9 item 6** — 'Whether the 32X wires it was not found. Tag the 32X pinout `unknown`.'
- **docs/research/docs-census.md, §3** — 32X service manual (Genesis 32X VA0/VA1 schematics) is held; pin-level confirmation route exists but was not performed in M0.

## How it could be settled

Document route: 32X service-manual schematics (docs-census §3.17) for the IVECF/vector pin wiring. No test ROM can settle unconnected pins; lab work is schematic/netlist confirmation, listed in the lab queue as board inspection.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::external_vectors`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
