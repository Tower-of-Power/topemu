---
system: jag
component: "Cartridge configuration word"
question: "Do released cartridges carry a `$400` byte other than `$04`, and does a console accept the 8-bit and 16-bit settings?"
impact: resolved
impact_note: "the fields and the stock values are known; only a check on cartridges and a console remains"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3805 — Cartridge configuration word and bus settings

- System — `jaguar`
- Impact — resolved
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

Do released cartridges carry a `$400` byte other than `$04`, and does a console accept the 8-bit and 16-bit settings?

The first question filed here is answered: what the fields mean, and which `MEMCON1` and `MEMCON2` values retail firmware leaves.

## Why it matters

A wrong ROM width makes the cartridge unreadable. A wrong speed changes timing, and a wrong I/O speed corrupts external reads of DSP space.

## What the references say

The [hand-over specification](../specs/jag/cartridge-handoff.md) has the answer. Bits 4:1 of the byte at `$800400` become `ROMWIDTH` and `ROMSPEED`, over a base of `$1861`, and `MEMCON2` is `$35CC`. The writes were observed on both retail ROMs in an emulator, with six different bytes on Series K. The field meanings are official (Software Reference Manual V10, p. 12). `$04` gives 32 bits at the slowest speed, as the earlier inference said.

The retail Jaguar CD expansion ROM (SHA-1 `73883e7a6e9b132452436f7ab1aeaeb0776428e5`) holds the long `$00000000`
at offset `$400`, which is 8 bits at the slowest speed (observed in the image).

## How it could be settled

List the byte at `$400` over a cartridge library by hash. Start a cartridge with `$00` and one with `$02` on a console.

## Current implementation choice

None in the emulator. Stock firmware sets its own values. The open ROM applies the byte as the specification says.
