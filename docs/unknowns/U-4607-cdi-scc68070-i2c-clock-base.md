---
system: cdi
component: "SCC68070 I2C"
question: "Is the I2C bit clock derived from the oscillator divided by 4, as the 1993 specification states, or from the oscillator divided by 2 over a programmed divisor, as a published register list states?"
impact: resolved
impact_note: "I2C transfer duration"
filed_from: "[SCC68070 I2C](../../crates/top-scc68070/src/i2c.rs)"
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

Philips Semiconductors, *SCC68070 Product specification*, April 1993, Table 54 (page 66) lists
the 31 divisors with the bit rate at two oscillator frequencies (official). Divisor 78 gives
126.025 kHz at 19.6608 MHz and divisor 150 gives 100 kHz at 30 MHz. Both are the oscillator
divided by 2 and by the divisor. The published register list says the same. The divider of 4 in
§5.13 does not describe the bit clock.

## Current behaviour

`i2c::I2C_DIVISORS` holds the table in processor clocks, which are the oscillator divided by 2.

## How to resolve

Answered by the table. A measurement on a board with an I2C device would confirm it.
