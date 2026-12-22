---
system: a7800
component: "POKEY apertures on untraced boards"
question: "How wide are the `$0440`, `$0450` and `$0800` apertures, and which `$4000` boards are write-only?"
impact: low
filed_from: "[S-A78-POKEY wiring specification](../../crates/top-core/src/a7800/sound.rs) (issue #585)"
---
# U-1838 — POKEY apertures on untraced boards

- System: `a7800`
- Component: cartridge decode
- Impact: **low**

## Question

How wide are the `$0440`, `$0450` and `$0800` apertures on the boards that use them, do they mirror further, and which `$4000` boards are write-only?

## Why it matters

Software that probes for a POKEY, or writes past its 16 registers, can tell the difference.

## What the references say

- `$0450`: 16 bytes in A7800 and the FPGA core, 32 in js7800.
- `$0440`: in the A78 header and the FPGA core; A7800 does not decode it and ProSystem forwards only writes.
- `$0800`: 2 KiB in A7800 and the FPGA core, 32 bytes in js7800, 10 writes in ProSystem.
- Only the original `$4000` board has a traced schematic among the sources read.

See the [wiring specification](../../crates/top-core/src/a7800/sound.rs).

## How it could be settled

Obtain the logic equations or schematics of the modern boards, or sweep the ranges on real cartridges.

## Current implementation choice

16 bytes at `$0440` and `$0450`, the full window at `$0800` and `$4000`; write-only only where the board configuration says so.
