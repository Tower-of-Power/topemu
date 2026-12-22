---
system: sms
component: "Light Phaser"
question: "Which TH transition captures H on each SMS revision, and how long after the raster reaches a physical Light Phaser does its sensor change TH?"
impact: medium
impact_note: shot coordinates
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0450 — TH capture and Light Phaser propagation

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which TH transition captures H on each SMS revision, and how long after the raster reaches a physical Light Phaser does its sensor change TH?

## Why it matters

A CPU-controlled TH write and a photodiode pulse can give different latched coordinates.

## What the references say

Sega's gun procedure waits for TH low then reads the counter. [SMS manual, How the Gun Works](https://www.smspower.org/Development/SMSOfficialDocs) (official). MAME detects a driven-low TH released to high input for CPU writes and allows a delay in its sensor callback. GPGX checks a rising control-level bit for CPU writes and estimates a counter directly during sensor detection. ares checks a rising modeled output level. MiSTer uses a falling sensor transition. `ref: mame@14a711c:src/mame/sega/sms_m.cpp:25-68,104-135`, `ref: Genesis-Plus-GX@2499cd3:core/io_ctrl.c:505-515`, `ref: Genesis-Plus-GX@2499cd3:core/input_hw/lightgun.c:174-209`, `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:242-263`, `ref: mister-sms@bb77fbd:rtl/vdp.vhd:450-453` (single-source each).

## How it could be settled

Compare output-level toggles and changes of direction with a disconnected pad. Separately scope the photodiode, TH and sync while aiming at a known CRT position.

## Current implementation choice

Use the §1.3 SMS2 software edge rule. The VDP supplies the encoded H for the strobe's dot. Physical sensor polarity and propagation remain open in the [companion timing entry][edge].

[edge]: U-0401-sms-vdp-raster-edge-order.md
