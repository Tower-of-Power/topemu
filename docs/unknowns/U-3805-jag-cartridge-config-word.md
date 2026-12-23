---
system: jag
component: "Cartridge configuration word"
question: "What do the fields of the long at cartridge offset `$400` mean, and which `MEMCON1` and `MEMCON2` values does retail firmware leave at handoff?"
impact: high
impact_note: "an open boot ROM must set a ROM width and speed the cartridge can run at"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3805 — Cartridge configuration word and bus settings

- System — `jaguar`
- Impact — high
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

What do the fields of the long at cartridge offset `$400` mean, and which `MEMCON1` and `MEMCON2` values does retail firmware leave at handoff?

## Why it matters

A wrong ROM width makes the cartridge unreadable. A wrong speed changes timing, and a wrong I/O speed corrupts external reads of DSP space.

## What the references say

The [cartridge specification](../../crates/top-cart/src/microwire.rs), notes 9 and 10, calls the long a ROM configuration word and gives the marker `$04040404`. The bus specification defines the `MEMCON1` and `MEMCON2` fields. Neither connects the two. Reading one byte as `MEMCON1` low bits gives a 32-bit ROM at the slowest speed. That is an inference from the field positions, not a cited fact.

## How it could be settled

Find a statement in Atari's developer documentation. Otherwise record the `MEMCON1` and `MEMCON2` writes of a stock boot in the debugger for cartridges with different configuration words.

## Current implementation choice

None. Stock firmware sets its own values. The open ROM design accepts the known marker and uses 32 bits and the slowest speed.
