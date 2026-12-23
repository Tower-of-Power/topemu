---
system: tdo
component: "FMV cartridge, Woody bridge"
question: "How does `ADDRREG` select CL450 registers, CL450 DRAM, audio registers and ROM bytes, and does the register window repeat every 64 bytes?"
impact: high
impact_note: "every access to the decoders goes through it"
filed_from: "[FMV cartridge specification](../specs/tdo/fmv-cartridge.md) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3740 — Indirect addressing in the FMV cartridge

## Question

What does the value written to `ADDRREG` (`0x0340_C008`) mean for each indirect port (`ROMREG`,
`AUDREG`, `VIDREG`)? Is it a byte or a word address, does it increment, and how do CL450 address
bits 20:19 (DRAM bank, registers, coded data port) follow from it? Does the window repeat, since
only `A5..A2` reach the cartridge?

## Why it matters

The cartridge software loads the CL450 program and sends every command through these ports. A wrong
mapping stops the device at its first step.

## What the references say

- Survey in `crates/top-machine-tdo/src/pbus.rs` §8 (`official (vendor source)`): names the ports and
  says `VIDREG` reaches CL450 registers or the low DRAM port. It gives no address layout.
- CL450 manual §4.1, table 4-1 (`official`): the chip decodes bits 20:19 of a byte address and
  registers use bits 7:1.
- FZ-1 Technical Guide §4-5 (`official`): only `A5..A2`, `A14` and `A15` are on the connector.

## How it could be settled

A second research pass over the vendor drivers by an agent that will not implement the device, then
a probe on a console with a cartridge.

## Current implementation choice

None. The cartridge is not implemented, and its register window behaves as an empty slot.
