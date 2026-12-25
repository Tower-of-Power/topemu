---
system: cdi
component: "SCC68070 UART"
question: "Which UART control code enables a direction, 00 as Table 62 says or 01 as working software implies, and exactly when are the transmitter flags set?"
impact: medium
impact_note: "a wrong code leaves the serial port dead"
filed_from: "[SCC68070 UART](../../crates/top-scc68070/src/serial.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4609 — UART enable codes and transmitter flags

## Question

Which UART control code enables a direction, 00 as Table 62 says or 01 as working software
implies, and exactly when are the transmitter flags set?

## Why it matters

With the wrong code the system software never gets a transmitter-ready flag or a received byte.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, Table 62 (page 71) lists
00 as enable, 01 as disable and 10 and 11 as illegal (official). Page 72 says that reset clears
every used bit of the status register, transmitter ready included, while the command register is
cleared to 00; an enabled idle transmitter would be ready (official, contradicts the table).
MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`,
`src/devices/machine/scc68070.cpp:647-661` and `:692-697`, enables on 01 (medium). The specification
names the ready and empty flags without saying when they change.

## Current behaviour

`serial::Uart` enables on 01. Ready means enabled with a free holding register, empty means a
free shift register too.

## How to resolve

Read how a player's system ROM sets up the port, or run a test program on a player.
