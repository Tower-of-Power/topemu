---
system: nes
component: "PPU bus sub-dot and dummy-fetch timing"
question: "What is the complete cartridge-edge waveform across inactive ALE, PPUMASK transitions, odd-frame handoff and empty sprite slots on RP2C02G, RP2C07 and UA6538?"
impact: high
impact_note: mappers can react to an unstrobbed address edge or distinguish identical addresses by their separate read strobes
filed_from: "NES PPU research (#499)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1115 — PPU bus sub-dot and dummy-fetch timing

- System — `nes`
- Impact — high
- Source keys and contract — [Ricoh PPU specification](../../crates/top-ppu/src/lib.rs), S-NES-PPU #499, M-NES epic #353

## Question

What is the complete cartridge-edge waveform across inactive ALE, PPUMASK transitions, odd-frame handoff and empty sprite slots on RP2C02G, RP2C07 and UA6538?

## Why it matters

Mappers can react to an unstrobbed address edge or distinguish identical addresses by their separate read strobes.

## What the references say

[PPU rendering](https://www.nesdev.org/wiki/PPU_rendering) and the [Visual 2C02 fetch discussion](https://forums.nesdev.org/viewtopic.php?p=120636) establish two sprite nametable reads on RP2C02 and describe the mixed first address. [Idle bus discussion](https://forums.nesdev.org/viewtopic.php?t=25289) leaves details of the low-address latch open. Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/NesPpu.cpp:647–665,748–760,899–955,1404–1415,1484–1489`) and ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/ppu/render.cpp:136–199`) expose logical addresses and reads without full pin phasing. Both approximate the second dummy read as an attribute fetch. They also differ on the empty-slot pattern row.

## How it could be settled

Record simultaneous ALE, AD0–AD7, cart-edge A0–A13, /RD and /WR. Vary background and sprite banks, payloads, scroll, the number of selected sprites and register strobe phase on named revisions.

## Current implementation choice

Preserve every address edge and strobe in order. Follow RP2C02 die evidence for the two nametable reads and their timing. Use the reference model for unresolved cases, including empty-slot row fallback.
