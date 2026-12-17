<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1469 — ARM7TDMI instruction vectors

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/armv4t.rs`), M-A26 epic #317, issue #416

## Question

Which public ARM7TDMI instruction vectors exist, do they include Thumb and the cycle kind of every bus cycle, and which instructions do they exclude?

## Why it matters

Without an independent expected value, the core can only be compared with itself or with Stella and Gopher2600, which run Thumb only.

## What the references say

M-GBA P0b (#461) and the 3DO issue #436 ask the same question; neither is answered when this header was written. Stella and Gopher2600 do not publish vectors. Confidence: none.

## How it could be settled

Resolve P0b #461 and read what the vectors cover. If they exclude coprocessor or unpredictable cases, add dedicated Thumb cartridge programs under `testroms/a2600/`.

## Current implementation choice

Cycle gate: the Thumb rows of the cycle table and a self-checking test program.
