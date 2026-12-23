---
system: cdi
component: "SCC68070 I2C"
question: "Is the I2C bit clock derived from the oscillator divided by 4, as the 1993 specification states, or from the oscillator divided by 2 over a programmed divisor, as a published register list states?"
impact: low
impact_note: "I2C transfer duration"
filed_from: "[SCC68070 serial](../../crates/top-scc68070/src/serial.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4607 — I2C clock base

## Question

Is the I2C bit clock derived from the oscillator divided by 4, as the 1993 specification states,
or from the oscillator divided by 2 over a programmed divisor, as a published register list
states?

## Why it matters

It sets how long a transfer to an I2C device takes. Few CD-i devices sit on that bus.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, §5.13 gives oscillator / 4
for the UART and I2C (official). A published register list gives SCL as oscillator / 2 / divisor
(single source). The table of the specification that should settle it was not read.

## Current behaviour

No I2C timing is modelled.

## How to resolve

Read the clock-control table of the specification (page 66 of the 1993 edition).
