---
system: cdi
component: "SCC68070 I2C"
question: "Which status register writes make a start, a repeated start and a stop, how does a master start to receive, and how long do the conditions take?"
impact: medium
impact_note: "boards that have an I2C device"
filed_from: "[SCC68070 I2C](../../crates/top-scc68070/src/i2c.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4612 — I2C bus conditions

## Question

Which status register writes make a start, a repeated start and a stop, how does a master start
to receive, and how long do the conditions take?

## Why it matters

A driver that uses a sequence the model does not know would wait for an interrupt forever.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, §10 describes the registers
bit by bit and gives no programming sequence (official, no detail). MAME at commit
`6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`, `src/devices/machine/scc68070.cpp:842-1297`, works
with the drivers of the machines it runs and marks the block as worth another look (medium).

## Current behaviour

`i2c::I2c` follows the sequences observed there; a start and a stop take one bit time each.

## How to resolve

The user manual of the chip, or the drivers of a board with an I2C device.
