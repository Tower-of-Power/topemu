---
system: cdi
component: "SCC68070 UART on CD-i boards"
question: "What feeds the UART external clock pin on CD-i boards, and at which baud rates does the system ROM run the UART?"
impact: low
impact_note: "serial port speed; the port is not needed by ordinary titles"
filed_from: "[SCC68070 serial](../../crates/top-scc68070/src/serial.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4606 — UART external clock source on CD-i boards

## Question

What feeds the UART external clock pin on CD-i boards, and at which baud rates does the system
ROM run the UART?

## Why it matters

The standard baud rates assume a 4.9152 MHz source. With only the 30 MHz class oscillator the
divisors give non-standard rates, so a board that wants standard rates must feed the external
pin.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, §5.13 and the UART section
give the divisors and the two clock sources (official). The board wiring is in the player
service manuals, which were not read.

## Current behaviour

`serial::Uart` takes the edges of the pin from its caller. `top-machine-cdi` assumes the
standard 4.9152 MHz source.

## How to resolve

Read the service-manual schematic of a Mono-I player.
