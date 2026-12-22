---
system: pcfx
component: "PC-FXGA boot with no host attached"
question: "Which parallel signals and ROM mirrors does the BIOS need for hostless boot, and what CPU and device state does the real loader leave at program entry?"
impact: medium
impact_note: "card boot and HuEXE programs."
filed_from: "[PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md) report (S-FX-GA #668) on 2026-12-21"
---
# U-1754 — PC-FXGA boot with no host attached

## Question

Which parallel signals and ROM mirrors does the BIOS need for hostless boot, and what CPU and device state does the real loader leave at program entry?

## Why it matters

Needed for CD boot and multi-file HuEXE programs.

## What the references say

The board table gives three 8-bit debugger port addresses at `0xF8000000`, `0xF8000002` and `0xF8000004` and lists ROM mirrors beginning at `0xFF000000`. The gate-array map gives the wider ROM decode. PCFXemu uses a broad parallel mirror with a small handshake and starts a parsed HuEXE image after a fitted delay. Its loader documents a working model subset of segment layout, symbols and startup. Exact segment flags, relocation, BSS and BIOS ABI state beyond that subset are unverified.

The [Aurora specification](../../crates/top-huc6273/src/lib.rs) identifies the sources and confidence levels.

## How it could be settled

Capture a hostless CD boot and a multi-file debugger upload, then compare bus accesses, memory and CPU state at transfer to the guest.

## Current implementation choice

None yet. The specification defines the documented behavior.

Phase G uses the specified repeating latch for the hostless BIOS path and
applies validated HuEXE uploads at cold cut zero, with the final image's
entry and r3 set to `0xE00`. Confirm the latch and cold handoff with the
media probe before extending the modeled ABI.
