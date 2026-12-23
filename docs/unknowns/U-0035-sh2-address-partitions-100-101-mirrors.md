---
system: 32x
component: "SH-2 cache / address map"
question: "What do SH-2 address partitions 100 and 101 (absent from Hitachi Table 8.2) decode to, and do the $80000000/$A0000000 undocumented mirrors exist?"
impact: medium
impact_note: address decode must not alias by accident
---
# U-0035 — SH-2 address partitions A31-A29 = 100/101 and undocumented mirrors

- System: `32x`
- Component: SH-2 cache / address map
- Impact: **medium** — address decode must not alias by accident
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What do SH-2 address partitions 100 and 101 (absent from Hitachi Table 8.2) decode to, and do the $80000000/$A0000000 undocumented mirrors exist?

## Why it matters

Ymir treats 100 as a data-array mirror and 101 as a cache-through mirror, plus two further mirror windows. None of that is in the Hitachi table. An emulator implementing (or omitting) these mirrors changes what diagnostic and homebrew address probes observe.

## What the references say

- **docs/research/sh2-deep-dive.md, §5.2 and §9 item 10** — Table 8.2 lists 000/001/010/011/110/111 only; 100/101 'Not in Table 8.2'; Ymir's mirrors are `single-source` (`sh2.hpp` comments). 'Do not implement them as official.'

## How it could be settled

Self-measuring SH-2 ROM (E1.7): probe reads/writes in partitions 100/101 and the claimed mirror windows against known cache/SDRAM contents; store decode results in save RAM. Saturn hardware is an equally valid chip-level target and may be easier to instrument.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::array_mirrors`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
