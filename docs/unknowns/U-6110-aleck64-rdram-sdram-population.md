---
system: arcade
component: "Aleck 64 RDRAM and auxiliary SDRAM"
question: "How much RDRAM is fitted on E90 and E92 PCBs (4 MiB vs 8 MiB), and what is the physical address map, size, and timing of the CPU-only auxiliary SDRAM?"
impact: high
impact_note: "determines main memory sizing, boot probing, and external bus decode"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6110 — Aleck 64 RDRAM capacity and auxiliary SDRAM decode

## Question

How much RDRAM is fitted on the Seta E90 and E92 motherboards (4 MiB like base
retail `NUS-001`, or 8 MiB like an Expansion Pak-equipped N64), and what are the
exact physical address range, size, bus width, mirroring, and wait states of
the auxiliary CPU-only SDRAM?

## Why it matters

Software probes memory capacity during IPL3/boot and allocates frame buffers,
assets, and arcade state accordingly. In retail N64, any physical access at or
above `0x8000_0000` stops the VR4300 (`top-n64/src/map.rs`).

## What the references say

- **N64brew wiki, *Memory Map*** (`consensus` for the general bus architecture,
  `single-source` for the Aleck 64 note) states that Aleck 64 attaches
  additional CPU-access-only SDRAM on the external SysAD device region at
  `0x8000_0000`–`0xFFFF_FFFF`.
- **Secondary PCB parts notes** (`single-source`) list Toshiba `TC59S1616AFT`
  SDRAM chips on the E92 board and report 8 MiB of RDRAM (9 MB including the
  ninth bit) plus 4 MiB of CPU-only SDRAM.
- Other brief summaries describe Aleck 64 as a 4 MiB RDRAM board matching base
  retail N64. E90 vs E92 population differences are also unresolved.
- Note that VR4300 `KSEG0`/`KSEG1` strip the top three bits and only reach
  physical `0x0000_0000`–`0x1FFF_FFFF`; reaching physical `>= 0x8000_0000`
  requires TLB entries or 64-bit `XKPHYS`.

## How it could be settled

Inspect high-resolution E90 and E92 PCB photographs for RDRAM and SDRAM part
markings and trace chip-select lines. Trace guest TLB setup and memory probes
on Aleck 64 boot code or run a probe ROM on hardware.

## Current implementation choice

No driver yet. Keep `Rdram` capacity parameterized (4 MiB or 8 MiB via
`Board::new(expansion_pak)`) and add an optional external-region hook on
`top-n64::board::ProcessorBus` for auxiliary SDRAM.
