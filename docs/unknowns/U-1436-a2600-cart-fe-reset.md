---
system: a2600
component: cartridge
question: "Does a cold reset access $01FE on every board revision, and does an arbitrary following byte change the bank using D5 alone?"
impact: high
impact_note: "Decathlon can fetch an invalid vector from bank 1."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1436 — FE reset and next-cycle data

- System — `a2600`
- Impact — high
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Does a cold reset access $01FE on every board revision, and does an arbitrary following byte change the bank using D5 alone?

## Why it matters

Decathlon can fetch an invalid vector from bank 1.

## What the references say

Stella d3b63f6 selects with D5 and describes a possible recovery path in Decathlon (src/emucore/CartFE.cxx:49–104). Gopher2600 ad4c8d5 accepts only D7–D5 = 110 or 111 (hardware/memory/cartridge/mapper_scabs.go:139–191). MAME c94e98d suppresses the first trigger at reset (src/devices/bus/vcs/rom.cpp:251–301). The one-cycle lag has high confidence. Cold boot recovery has low confidence.

## How it could be settled

Capture address/data, the ROM bank select pin, and the first reset, JSR and RTS sequences on Decathlon and Robot Tank.

## Current implementation choice

Use the Stella D5 rule and preserve the physical reset bus cycles.
