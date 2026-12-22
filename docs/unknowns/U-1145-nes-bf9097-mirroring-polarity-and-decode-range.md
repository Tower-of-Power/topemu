---
system: nes
component: "Camerica `BF9097` (Mapper 71.1)"
question: "Is `BF9097` 1-screen mirroring decoded on `$8000–$9FFF` or `$8000–$BFFF`, and does bit 4 = `1` select `CIRAM A10 = 1` or `0`?"
impact: low
impact_note: "*Fire Hawk* (`BF9097`) and mapper 71.1 homebrew"
filed_from: "NES tier-1 and tier-2 board research (#513)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1145 — Camerica BF9097 mirroring polarity and register decode range

- System — `nes`
- Impact — low
- Source keys and contract — NES / Famicom cartridge images, board contract and tier-1 boards (`crates/top-cart/src/nes/mod.rs`), S-NES-BOARD #513, M-NES epic #353

## Question

On Camerica `BF9097` (Mapper 71 submapper 1, *Fire Hawk*), is the 1-screen mirroring register decoded across `$8000–$9FFF` only or across `$8000–$BFFF`, and does writing bit 4 = `1` drive `CIRAM A10 = 1` (Screen B, `$2400`) or `CIRAM A10 = 0` (Screen A, `$2000`)?

## Why it matters

*Fire Hawk* is the sole licensed/unlicensed retail title known to use `BF9097` 1-screen mirroring; inverting bit 4 polarity swaps nametable pages A and B relative to the PPU scroll/nametable base bits if software assumes a fixed initial page.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Codemasters/BF909x.h:27-39`) decodes `$8000–$BFFF` as the mirroring register once `BF9097` mode is active (auto-enabled on a write to `$9000` or via submapper 1) and maps `bit 4 == 1` to `ScreenAOnly` (`CIRAM A10 = 0`) and `bit 4 == 0` to `ScreenBOnly` (`CIRAM A10 = 1`). ares (`f14ca405`: `ares/fc/cartridge/board/camerica-bf909x.cpp:51-64`) decodes `$8000–$9FFF` only (ignoring `$A000–$BFFF`) and wires `CIRAM A10 = bit 4` (`0` = Screen A, `1` = Screen B). NESdev documents `$8000–$9FFF` as the mirroring register driving `CIRAM A10` from bit 4.

## How it could be settled

Continuity check or logic probe on a genuine Camerica `BF9097` (*Fire Hawk*) PCB checking `CPU A13`/`A14` decode on the mirroring latch and verifying `CIRAM A10` voltage when bit 4 is written `0` vs `1`.

## Current implementation choice

Follow Mesen2 (`b9fa69dd`) as baseline for submapper 1 (`BF9097`) pending a PCB measurement, while explicitly gating `BF9097` mirroring on submapper 1 (or verified hash correction) rather than silently mutating `BF9093` (submapper 0) on `$9000` writes in strict NES 2.0 mode.
