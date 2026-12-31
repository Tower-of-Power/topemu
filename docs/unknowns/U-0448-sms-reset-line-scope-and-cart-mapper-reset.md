---
system: md / pbc
component: "Reset lines"
question: "Which components see the MD host warm-reset signal in /M3 mode?"
impact: medium
impact_note: warm restart
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0448 — Warm reset domains and cartridge state

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which components see the MD host warm-reset signal in /M3 mode? What happens to CPU, VDP, mapper, WRAM and I/O latches on each physical reset line?

## Why it matters

A warm reset may preserve RAM and cartridge state. Software can observe both after restarting.

## What the references say

Export SMS1 Reset is an active-low polled input. Mark III, Japanese SMS, SMS2, GG and PBC lack that SMS button. [Reset Button](https://www.smspower.org/Development/ResetButton) (single-source). MAME identifies the Japanese console control as Rapid. A software reset of an emulated machine does not establish a board connection. `ref: mame@14a711c:src/mame/sega/sms.cpp:397-434` (single-source).

## How it could be settled

Trace reset pins on a named MD/PBC combination, start from distinctive RAM and mapper state, press host Reset and observe the first fetch and selected bank.

## Current implementation choice

Only expose the SMS1 polled Reset on appropriate boards. Keep physical MD host reset-domain mapping unresolved. §3.2 applies only to direct boot.

The host's warm reset of an emulated console restarts everything inside it and leaves the devices in the controller ports alone, with their own counters and latches, because the connector has no reset line. Whether the supply on pin 5 dips on a real restart, and whether a Paddle or Sports Pad would then restart too, is not known.
