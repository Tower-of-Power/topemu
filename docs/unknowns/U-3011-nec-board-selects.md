---
system: snes
component: "NEC DSP board decode boundaries"
question: "Which chip-select and mirror boundaries do the LoROM, MAD-2 HiROM and SETA PCBs decode?"
impact: medium
impact_note: "An extra alias can shadow program ROM or SRAM. A missing alias changes which bus cycles reach a DR transfer."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3011 — NEC DSP board decode boundaries

- System — `snes`
- Impact — medium
- Source keys and contract — [S-SNES-NEC](../../crates/top-core/src/snes/chips/nec_dsp.rs), #908, M-SNES D1/D6 (#651)

## Question

Which chip-select and mirror boundaries do the LoROM, MAD-2 HiROM and SETA PCBs decode?

## Why it matters

An extra alias can shadow program ROM or SRAM. A missing alias changes which bus cycles reach a DR transfer.

## What the references say

**Single-source (Mesen2)** combines two LoROM DSP-n windows and
uses narrower SETA windows (`Core/SNES/Coprocessors/DSP/NecDsp.cpp:26–55`).
ares's board database distinguishes 1B0N, 1B5B and 2B3B, and maps wider
SETA windows (`mia/Database/Super Famicom Boards.bml:162–182,272–281,440–450,834–890`).
MAME 0.289 likewise distinguishes fewer or more LoROM window banks by
mapper class, with a special ST011 high-bank read exclusion
(`src/mame/nintendo/snes.cpp:229–239,1218–1229,1258–1262`).
[nocash's PCB map](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm)
also shows wider 1B3B/1B5B windows and narrower MAD-2 selectors.
These sources agree on the byte lanes at the common addresses.

## How it could be settled

Trace chip select, SRAM enable and data transceiver direction while
reading and writing each bank at both sides of the documented boundaries.
Include 1B3B-01, 1B5B-02, 2B3B-01, both 1K1X revisions,
2K3X and the three SETA specimens.

## Current implementation choice

Use the port aliases and boundaries of pinned Mesen2, including
its additional LoROM aperture and narrower SETA selection. Retain the
named PCB decode evidence for a hardware correction.
