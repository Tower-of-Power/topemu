---
system: gb
component: "HuC1 / HuC3 cartridge IR"
question: "What do HuC3 IR upper bits `7..1` read back, do HuC1/HuC3 photodiodes fade like CGB `RP` or sense DC, and how do CGB `RP` and cartridge IR interact when both are active?"
impact: low
impact_note: "HuC1/HuC3 IR titles and DMG↔CGB cross-IR sessions"
filed_from: "[Game Boy link, pair, IR and printer spec](../../crates/top-core/src/gb/pair.rs) (issue #769) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2068 — HuC1 and HuC3 cartridge IR readback bits, sensing curve and CGB RP coexistence

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy link, pair, IR and printer specification (`crates/top-core/src/gb/pair.rs`), R-LINK #769, M-GB epic #742

## Question

On real Hudson Soft HuC1 and HuC3 cartridges, what values do upper bits `7..1` of the HuC3 IR register at `$A000–$BFFF` (mode `$0E`) read back, do the HuC1 and HuC3 photodiodes exhibit CGB-like warm-up and AC-coupled continuous-signal fade or direct DC sensing, and how do a cartridge's IR transceiver and a CGB's built-in `RP` transceiver interact when both are active in the same session?

## Why it matters

Japanese HuC1/HuC3 titles ("GB KISS" / Pokémon TCG 1 JP / Robopon / Pocket Family GB2) communicate over cartridge IR, including cross-communication between DMG+HuC1/HuC3 and CGB consoles; wrong upper-bit masks or shared transceiver state break software that polls both ports.

## What the references say

Pan Docs documents HuC1 reading `$C1` (light) / `$C0` (dark) (`src/HuC1.md:45–47`) and HuC3 using bit 0 for IR while noting `D7` is unconnected/open-bus on the HuC3 chip (`src/HuC3.md:61–65,83–85`). SameBoy returns `$C0 | sensed` for HuC1 (`Core/memory.c:409–410`) and `0 | sensed` for HuC3 with a note asking what the remaining bits read (`Core/memory.c:371`); SameBoy also shares a single warm-up/fade state between CGB `RP` and HuC1/HuC3 and notes that simultaneous CGB + cartridge IR behaves inaccurately (`Core/timing.c:144–150`). Gambatte synthesizes a hardcoded 40 kHz Sony remote pulse on HuC3 reads (`libgambatte/src/mem/huc3.cpp:75–116`) and does not implement HuC1 IR. mGBA (`src/gb/mbc/licensed.c:58–83`, `src/gb/mbc/huc-3.c:118–178`) and ares (`ares/gb/cartridge/board/huc1.cpp`, `huc3.cpp`) do not implement HuC1 or HuC3 IR. Single-source (SameBoy) for HuC3 readback and cartridge IR dynamics.

## How it could be settled

Probe real HuC1 and HuC3 cartridges on DMG and CGB hardware with an IR test ROM and external 940 nm LED: log full 8-bit reads at `$A000–$BFFF` under dark and sustained illumination (checking open-bus pull-up on HuC3 bits `7..1` and whether continuous light fades), and exercise `RP` and cartridge IR concurrently on a CGB.

## Current implementation choice

Independent per-endpoint transceivers for console `CgbRp` and cartridge `HuC1`/`HuC3` per `crates/top-core/src/gb/pair.rs` §8, using `$C0`/`$C1` for HuC1 and `$00`/`$01` for HuC3 until hardware captures settle the upper bits and fade curve.

## CART2 implementation findings

The cartridge exposes a deterministic peer light input and LED output.
HuC1 includes local LED feedback in its sensor value. HuC3 returns its peer
sensor in bit 0 and drives upper bits low. Receiver timing and CGB port
coexistence still require measurements.
