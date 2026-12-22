---
system: gb
component: "Pocket Sonar address and write decoding"
question: "Which addresses mirror the sample register and which write bits qualify ping, mode and ROM banking?"
impact: high
impact_note: "Decode affects sample advancement and mapper access"
filed_from: "[Barcode Boy](../../crates/top-core/src/gb/barcode.rs) and [Pocket Sonar](../../crates/top-core/src/gb/cart/sonar.rs) specs (issue #821)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2021 — Pocket Sonar bus address and write decoding

- System — `gb`
- Impact — high
- Source keys and contract — [Pocket Sonar spec §2 and §3](../../crates/top-core/src/gb/cart/sonar.rs), #821

## Question

Which addresses mirror `$A000` and which bus signals advance the sample? Does `$0000..$1FFF` gate sonar reads, and which address and data bits actually qualify mode, pulse and ROM bank writes?

## Why it matters

An overly broad decode can consume samples on unrelated bus activity. Wrong mode or bank wiring can hide ROM or block ping on a hardware probe or alternate driver.

## What the references say

Dan Docs identifies `$A000` as the polled port and reports no known use of the low write aperture or of the mode-clear write. GBE+ streams from the whole `$A000..$BFFF` range without enable-latch gating. It records mode and pulse bit 0 and checks for a full zero byte to recognise the falling pulse. MAME identifies the physical MBC1B but classifies the cart as ordinary MBC1. [Baxter, technical notes `4db249fe`, lines 29–44](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/docs/technical/Pocket_Sonar.txt#L29-L44), [GBE+ `4db249fe`, `mbc1.cpp:173–259`](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/dmg/mbc1.cpp#L173-L259), [MAME `fae79e2a`, board entry](https://github.com/mamedev/mame/blob/fae79e2a5c8b99e325f00e515c2610e094773276/hash/gameboy.xml#L28181-L28205).

## How it could be settled

Trace cart address, data and read/write strobes through a cartridge interposer. Sweep the sample aperture, write aliases with one address bit changed at a time, vary the low-aperture enable and test mode/pulse writes including `$00`, `$01`, `$02` and `$FF`. Compare both ROM windows during the sweep.

## Current implementation choice

Stage 1 selects the known 32-bank geometry, uses GBE+'s aperture and pulse fallback, and preserves side-effect-free debugger inspection. No SRAM is exposed.
