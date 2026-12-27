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

- Portfolio OS (`trapexit/portfolio_os` at `bee7b0c8e4287083c73cb5497b658880c9e7af8e`,
  `src/drivers/fmv/Woody.c:55-97`, `FMVROM.c:40-57`, `Woody.h:43-88`,
  `official (vendor source)`):
  - CL450 internal register access writes `(reg_byte_offset >> 1) | (1 << 10)` to `ADDRREG` and
    reads or writes `VIDREG` (low 16 bits).
  - Low CL450 DRAM reads write `byte_address >> 1` (bit 10 clear) to `ADDRREG` and read `VIDREG`.
  - Audio register accesses write the register index to `ADDRREG` and access `AUDREG` (low 8 bits).
  - Cartridge ROM reads write the byte address to `ADDRREG` (and `byte_address >> 1` to `LFSRREG`)
    and read one byte from `ROMREG` bits 7:0 without relying on auto-increment.
- CL450 manual §4.1, table 4-1 (`official`): the chip decodes bits 20:19 of a byte address and
  registers use bits 7:1.
- FZ-1 Technical Guide §4-5 (`official`): only `A5..A2`, `A14` and `A15` are on the connector.

## How it could be settled

Probe a console with a cartridge across offset `0x3c`, aliases at `0x40..0x3ffc`, `ADDRREG` bits
above bit 10 or in bits 9:7, ROM addresses past the physical ROM size, and reads/writes to
wrong-direction registers.

## Current implementation choice

The standalone Woody bridge (`crates/top-tdo/src/fmv/bridge.rs`) implements the documented word
offsets `0x00..=0x38`, routes `VIDREG` to `top-cl450::Host` only when `ADDRREG` has bit 10 set
and bits 9:7 and 31:11 clear, and serves `ROMREG` bytes up to 2 MiB when `UNC_NOROM` is clear
(returning 0 when `UNC_NOROM` is set or past the supplied ROM slice). Offset `0x3c`, offsets
`>= 0x40`, unaligned offsets, `AUDREG`, wrong-direction accesses and non-register `ADDRREG` values
return `BridgeError::UnsupportedAccess`. No machine connects the bridge yet, so the console window
still behaves as an empty slot.
