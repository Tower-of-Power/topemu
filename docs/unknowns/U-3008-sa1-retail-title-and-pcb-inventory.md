---
system: snes
component: "SA-1 retail PCB inventory"
question: "Which exact PCB and battery wiring does *Pachi-Slot Monogatari - PAL Kougyou Special* use, and do all 34 deduplicated retail titles match verified PCB specimens?"
impact: low
impact_note: "verified board catalogue recipes and MAME `snes.xml` misclassification cleanup"
filed_from: "[SA-1 coprocessor specification](../../crates/top-core/src/snes/chips/sa1.rs) (issue #904) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3008 — SA-1 PCB revision survey and MAME snes.xml misclassification reconciliation

- System — `snes`
- Impact — low
- Source keys and contract — SA-1 coprocessor specification (`crates/top-core/src/snes/chips/sa1.rs`), S-SNES-SA1 #904, M-SNES epic #651

## Question

Which exact physical PCB code and battery-routing schematic does *Pachi-Slot Monogatari - PAL Kougyou Special* use for its zero-BW-RAM battery-backed I-RAM configuration, and are there any additional regional/revision SA-1 PCBs beyond `SHVC-1L0N3S-01`, `SNSP-1L0N3S-01`, `SHVC-1L3B-01/02/10/11`, `SHVC-1L5B-11/20`, `BSC-1L3B-01`, and `BSC-1L5B-01` among the 34 deduplicated retail titles?

## Why it matters

TopEmu's verified board catalogue (`top-cart/src/snes/mod.rs`, D8) binds canonical PRG digests to exact PCB rows and persistent-memory extents; misclassified entries (such as MAME 0.289 tagging *PGA Tour Golf* as `lorom_sa1` and *Pachi-Slot Monogatari - PAL Kougyou Special* as plain `lorom`) would miswire memory and battery saves if imported unreviewed.

## What the references say

MAME 0.289 `hash/snes.xml` lists 34 `lorom_sa1` parent entries, erroneously including `pga` (*PGA Tour Golf*, a 1992 non-SA-1 LoROM cartridge confirmed on a `D411` board by Snes Central) while tagging `pslotmp` (*Pachi-Slot Monogatari - PAL Kougyou Special*) as plain `lorom`. Mesen2 (`20ba206cef`: `Sa1.cpp:910–922`) explicitly handles *Pachi-Slot Monogatari - PAL Kougyou Special* as an SA-1 cartridge whose battery backs the 2 KiB I-RAM when BW-RAM is absent. ares (`f14ca4059b`: `mia/Database/Super Famicom Boards.bml:78–105,353–395`) documents the `1L0N3S`, `1L3B`, `1L5B`, and `BSC-1L*` families; Snes Central surveys confirm `SHVC-1L3B-01/02/10/11` and `SHVC-1L5B-11/20` specimens. This complements `U-1575` (filed in `#859`).

## How it could be settled

Verify PCB photographs and canonical PRG SHA-256 digests for all 34 deduplicated retail SA-1 titles, specifically documenting the board identifier and battery wiring of *Pachi-Slot Monogatari - PAL Kougyou Special* and confirming every regional/revision variant.

## Current implementation choice

Record 34 deduplicated retail SA-1 titles (excluding *PGA Tour Golf* and including *Pachi-Slot Monogatari - PAL Kougyou Special* with battery-backed I-RAM) in the SA-1 spec (`crates/top-core/src/snes/chips/sa1.rs`, Used in) and require reviewed TopEmu board recipes rather than blind MAME slot import.
