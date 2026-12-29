---
system: arcade
component: "ALG 3DO Coyote interface board"
question: "What is the Coyote interface board schematic and JAMMA pinout, and do any cabinet switches or meters bypass PBUS?"
impact: high
impact_note: "governs coin, service, test, tilt, and arcade harness emulation"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6232 — Coyote interface board schematic, JAMMA pinout, and non-PBUS wiring

## Question

What is the exact circuitry, connector pinout, and signal mapping of the American Laser Games **Coyote** interface board bridging the arcade JAMMA/cabinet harness to the modified Panasonic 3DO? Specifically, do coin, service, test, tilt, coin meters, or coin lockouts communicate exclusively via PBUS packets (`0x4D` / `0xC0`), or does any line connect to SlowBus (`0x0310_0000..=0x031F_FFFF`), CLIO `ADBIO` (`0x0340_0084`), or XBUS?

## Why it matters

Without knowing whether any switch, coin pulse, meter, or lockout bypasses PBUS, cabinet I/O cannot be guaranteed complete against real arcade hardware.

## What the references say

- **Dragon's Lair Project / Archive3DO** (`single-source`, secondary) — confirm the Coyote board translates JAMMA, coin doors, switches, and arcade light guns to the 3DO unit and note arcade guns are not directly interchangeable with home 3DO `GameGun` peripherals. No schematic is published in reviewed sources.
- **Opera libretro & MAME** (`crates/top-machine-tdo/src/pbus.rs:23-25,637-642,684-691`, `single-source`) — expose ALG coin/service/start/holster inputs strictly inside PBUS packets (`0x4D` byte 1 bits `6:3` and `0xC0` byte 2), with no separate MMIO register block.

## How it could be settled

Trace a physical Coyote PCB (connector pinouts, shift registers/MCUs, and harness leads back to the 3DO DE-9 port, AV connector, or motherboard headers) and log PBUS/SlowBus/ADBIO activity during switch closures.

## Current implementation choice

No driver yet. Plan models cabinet inputs exclusively over PBUS (`0x4D` / `0xC0`) matching existing references until PCB traces prove additional lines exist.
