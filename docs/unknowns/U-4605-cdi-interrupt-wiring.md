---
system: cdi
component: "CD-i Mono-I board"
question: "Which device drives each SCC68070 interrupt input and DMA request line on the Mono-I board (video interrupt, CD interface, SLAVE), and which use autovectors?"
impact: high
impact_note: "nothing boots without the right interrupt wiring"
filed_from: "[CD-i board](../../crates/top-cdi/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4605 — Interrupt and request line wiring of the Mono-I board

## Question

Which device drives each SCC68070 interrupt input and DMA request line on the Mono-I board
(video interrupt, CD interface, SLAVE), and which use autovectors?

## Why it matters

The system ROM's drivers install handlers for fixed vectors. A device raised on the wrong input
never reaches its handler, so the player hangs at boot or loses the disc interface.

## What the references say

The SCC68070 specification (April 1993, §5.7 and §9) describes the inputs `IN2`, `IN4`, `IN5`,
`NMI`, `INT1`, `INT2` and the DMA request pins (official). The MCD212 datasheet (§3.8) describes
one interrupt output (official). Neither says how a CD-i board connects them. The CD interface
write-up names an interrupt vector register in the CDIC, which suggests a vectored interrupt
(write-up, single source). Player service manuals with schematics exist and were not read.

## Current behaviour

`top-cdi` decodes addresses only and wires no interrupt.

## How to resolve

Read the Mono-I service-manual schematic (documentation class); cross-check with the reference
emulator's documented behaviour.
