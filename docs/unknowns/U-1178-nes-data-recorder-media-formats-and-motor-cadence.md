---
system: nes
component: "Family BASIC Data Recorder (`HVC-008`)"
question: "What playback speed/jitter tolerances do retail tape-capable Famicom titles accept, and how should 88-CPU-cycle raw bitstreams coexist with `.wav` recordings?"
impact: medium
impact_note: "cross-emulator tape interoperability and save/load round-trip timing"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1178 — Family BASIC Data Recorder (`HVC-008`) software speed tolerances and container formats

- System — `nes`
- Impact — medium
- Source keys and contract — Family BASIC Keyboard, Data Recorder and Famicom 3D System (`crates/top-io/src/nes_famibasic.rs`), `S-NES-FAMIBASIC` #862, M-NES epic #353

## Question

What playback speed and pulse-width tolerances do all retail `HVC-008`-compatible Famicom titles (*Family BASIC* `v2.0A`/`v2.1A`/`v3.0`, *Excitebike*, *Wrecking Crew*, *Lode Runner*, *Mach Rider*, *Nuts & Milk*, *Castle Excellent*, and *Arkanoid II*) accept, and how should cross-emulator raw 1-bit files (headerless 88-CPU-cycle Mesen2 bitstreams) coexist with self-describing mono PCM `.wav` cassette recordings?

## Why it matters

Because `HVC-008` is an unframed 1-bit interface, playback timing errors directly corrupt software-timed FSK or pulse-width decoding. Mesen2's headerless raw format hardcodes 88 CPU cycles per bit (roughly 20,338.33 Hz on NTSC, varying by region) and only flushes samples during `$4016` writes, whereas ares defaults to 44,100 Hz externally framed streams. TopEmu requires deterministic, self-describing media identity and drift-free replay across frame splits and savestates.

## What the references say

Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`: `Core/NES/Input/FamilyBasicDataRecorder.h:12,94-143`, `Core/NES/NesConsole.cpp:385-393`, `Core/NES/NesConstants.h:9-26`) samples 1 bit every 88 CPU cycles (`2,112` NTSC / `2,816` PAL / `2,640` Dendy half-master ticks) into a headerless LSB-first bitstream and flushes only on `WriteRam` with strict `> 88` (`single-source`). ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`: `ares/fc/expansion/family-keyboard/famicom-data-recorder.cpp:11,16,38-119`, `ares/fc/system/system.cpp:50-73`) steps at `system.frequency() / frequency` (default `44,100 Hz`) on an independent thread (`single-source`). NESdev wiki (`Family_BASIC_Data_Recorder`) documents distinct software encodings (~2,100/4,200 Hz FSK in *Family BASIC*, 1,200 baud CUTS in *Castle Excellent*, Sharp MZ format in *Wrecking Crew*) (`single-source`).

## How it could be settled

Capture real-hardware save/load waveforms across all eight retail tape-capable titles and sweep synthetic playback speed offsets (±1% to ±10%) to establish accepted pulse-period bounds and verify `.wav` / `.fbt` interoperability.

## Current implementation choice

Represent tape media as a deterministic 1-bit comparator buffer with an explicit sample rate (fixed integer Hz such as `44,100 Hz` for new recordings and `.wav` imports, plus optional explicit 88-CPU-cycle import for Mesen2 raw bitstreams), advance strictly from the transport anchor via exact `u128` rational arithmetic on `DomainId::Nes`, and flush held `OUT0` levels continuously through the stop tick.
