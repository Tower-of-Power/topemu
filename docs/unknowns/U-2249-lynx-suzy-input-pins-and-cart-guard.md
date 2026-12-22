---
system: lynx
component: "Suzy input and cartridge ports"
question: "Do held directions remap immediately on LEFTHAND changes, how do SWITCHES cart bits track real strobes, and which blind cartridge-write intervals can be interrupted?"
impact: medium
impact_note: "Input pins, left-handed remapping and cartridge guard"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2249 — Input pins, left-handed remapping and cartridge guard

- System — `lynx`
- Impact — medium
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Do held directions remap immediately on LEFTHAND changes, how do SWITCHES cart bits track real strobes, and which blind cartridge-write intervals can be interrupted?

## Why it matters

Input sampling and serial storage depend on pin state and on when RCART reads or writes advance the cartridge.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/input_inline.h:28–138, src/types.h:89–100, src/suzy_inline.h:368–423,748–777 and src/media_inline.h:298–413) maps directions on host edges and does not model write-guard corruption. The period Hardware Addresses appendix defines opposite physical orientation labels and cart-inactive bits. The period pitfalls and bus documentation describe a guard around cart writes.

## How it could be settled

Hold each direction while toggling LEFTHAND independently of LCD flip. Probe cart-inactive input bits during cartridge activity, then sweep the next Suzy access through the write guard using a synthetic writable cartridge.

## Current implementation choice

Use the reference's logical input mapping, idle-zero cart indicators, one counter increment per real access with strobe low and no cartridge-write corruption.
