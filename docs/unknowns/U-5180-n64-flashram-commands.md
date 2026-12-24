---
system: n64
component: Cartridge FlashRAM
question: "How do the less documented FlashRAM chips differ, and which identifiers do games accept?"
impact: medium
impact_note: "saves of the titles that use FlashRAM; some check the identifier"
filed_from: "[Nintendo 64 hardware research](../research/n64/hardware.md) (section 8)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5180 — FlashRAM command timing and identifiers

## What is known

The N64brew wiki, page *Flash* (read 2026-12-24), documents the chip: the commands, the modes, the status bits, the identifiers of seven chips, which of them count in words, and times for two chips (MX29L1100 and MN63F8MPN). `crates/top-n64/src/flash.rs` holds these facts. The page calls itself a work in progress.

## What is not known

- The times of the five other chips. The code gives them the times of the MX29L1100, as ares `99a40a48` does.
- Whether the other Macronix chips behave as the MX29L1100: a longer read repeats the identifier, a write to the page buffer replaces its bytes, and the status bits start set. The code does the same for all six.
- The MX29L1100 "may need" two writes of the status and identifier commands before it switches, and the upper half of its first status read holds data of the previous mode. The page does not give the condition. The code has neither.
- Whether a command during an erase or a program is ignored or kept. The code ignores it, as ares `99a40a48` does.
- What a chip answers above its first 128 KiB. The code repeats the chip.
- Which identifiers each title accepts, and which chip each cartridge had. The code uses the MX29L1101_A when nobody selects another.
- The page says "bit 17" for the addresses without an answer and gives the range `0x1_0000` to `0x1_FFFF`. That range is bit 16 when counted from 0, and the code follows the range. ares tests `0x2_0000`.

## Current code path

`top_n64::flash::Flash`, plugged in by `top_n64::cartridge::Slot`.

## How to settle

A test program on a console with each cartridge board. For the accepted identifiers, a run of each title that uses this chip.
