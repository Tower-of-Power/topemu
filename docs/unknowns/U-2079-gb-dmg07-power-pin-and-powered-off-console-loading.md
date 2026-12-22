---
system: gb
component: "Four-Player Adapter (`DMG-07`)"
question: "Can 6-wire third-party cables back-power `DMG-07` via ports 2–4, what electrical mechanism causes powered-off GBA/GBA SP false `$FF` restarts, and what happens on mid-byte hot-plug?"
impact: low
impact_note: "Power-loss reset rules and mixed DMG/GBA hardware pitfalls"
filed_from: "[Game Boy Four-Player Adapter (`DMG-07`) spec](../../crates/top-core/src/gb/dmg07.rs) (issue #839) on 2026-12-20 (remapped from issue text `U-2065..U-2071`, which were already allocated by `#769` R-LINK)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2079 — DMG-07 power-pin back-feeding, powered-off GBA bleed and hot-plug transients

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy Four-Player Adapter specification (`crates/top-core/src/gb/dmg07.rs`), issue #839, M-GB epic #742 (remapped from issue text `U-2065..U-2071`, already allocated by `#769` R-LINK)

## Question

On OEM `DMG-07` PCB hardware: (1) are pin 1 (`VCC`) contacts on female ports 2–4 physically wired to the hub's power rail (allowing a third-party 6-wire cable to power the adapter without Player 1), or is only the captive Player 1 cable wired to `VCC`? (2) What exact electrical pull-up/bleed mechanism causes a powered-off GBA or GBA SP with a cartridge inserted in ports 2–4 to trigger false `$FF` Ping-restart sequences during Transmission phase? (3) What transient bytes or reset delays occur when Seat A or Seats B–D are physically plugged or unplugged mid-byte?

## Why it matters

Determines whether hot-plugging Seat A always cold-resets the hub regardless of Seats B–D, and explains a well-documented real-hardware pitfall for players mixing DMG/CGB/GBA hardware on a `DMG-07`.

## What the references say

Pan Docs (`728441ad5455`, `src/Four_Player_Adapter.md:8–14`) states that the `DMG-07` does not power on until Player 1's permanently attached cable (the only port with power wired) supplies `+5 V`. `gbdk-gb-4-player` (`44296d1fcd76`, `README.md:54–59`, `hardware_data_and_notes/dmg-07 4 player hardware notes.md:4–9,49–50`) confirms losing power on Player 1 resets the device, explicitly asks whether third-party wired-VCC cables on ports 2–4 could supply power, and documents that a powered-off GBA/GBA SP with a cartridge inserted plugged into ports 2–4 causes false-positive `$FF` detection that forces Transmission phase back to Ping phase (`hw-measured`). No emulator models powered-off GBA electrical bleed or mid-byte connector bounce.

## How it could be settled

Continuity-test pin 1 across all four ports on an opened `DMG-07` PCB, measure port `SOUT`/`SIN`/`SCK` voltages with a powered-off GBA SP (with and without cartridge) attached to port 2, and capture power-on startup delay from `+5 V` rise on port 1 to the first `$FE` `SCK` edge.

## Current implementation choice

Follow `crates/top-core/src/gb/dmg07.rs` §§1 and 5.5: Seat A (Player 1) is the sole power source (detaching Seat A immediately powers down and resets the `DMG-07` hub); unoccupied or detached Seats B–D are cleanly isolated and contribute `$00` without electrical bleed or false `$FF` triggers.
