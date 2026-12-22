---
system: nes
component: "Famicom 3D System (`HVC-031`/`HVC-032`)"
question: "What are the exact AC-drive cadence and LCD optical switching latency, how do mid-frame or static `OUT1` states behave, and what happens on DA-15 pass-through contention?"
impact: medium
impact_note: "stereoscopic eye pairing, 2D menu fallback, and `#864` presentation"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1179 — Famicom 3D System (`HVC-031` / `HVC-032`) LCD latency, mid-frame writes and pass-through

- System — `nes`
- Impact — medium
- Source keys and contract — Family BASIC Keyboard, Data Recorder and Famicom 3D System (`crates/top-io/src/nes_famibasic.rs`), `S-NES-FAMIBASIC` #862, M-NES epic #353

## Question

On physical `HVC-032` / `HVC-031` hardware, what is the exact AC-drive inversion cadence and liquid-crystal optical open/close latency relative to a `$4016` `OUT1` write, how do the shutters behave when `OUT1` toggles mid-active-frame or remains static for many frames (zero-DC protection shutoff versus held eye), and what occurs if a second `OUT1`-consuming peripheral is attached to `HVC-032`'s DA-15 pass-through?

## Why it matters

Neither reference emulator implements the Famicom 3D System. Determining the exact frame-eye latch boundary, stale-eye expiration window, 2D menu fallback when `OUT1` stays constant, and pass-through exclusion directly governs `#864` stereoscopic presentation across all eight retail 3D titles (*Tobidase Daisakusen*, *Highway Star*, *Falsion*, *JJ*, *Attack Animal Gakuen*, *Famicom Grand Prix II: 3D Hot Rally*, *Fuuun Shourin Ken*, and *Cosmic Epsilon*). Compare Master System SegaScope 3-D timing (`U-0453`).

## What the references say

NESdev wiki (`Famicom_3D_System`) specifies `$4016` bit 1 (`OUT1`, DA-15 pin 11) polarity as `0` = left eye open / right eye opaque and `1` = right eye open / left eye opaque, 3.5 mm TRS jack wiring (tip = left, ring = right, sleeve = GND), ±10 V peak zero-DC AC drive, and DA-15 pass-through (`single-source`). Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`: `Core/NES/NesTypes.h:414`) lists `GameInputType::Famicom3dSystem = 0x1D` marked `not supported yet` and has no device implementation. ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`: `ares/fc/expansion/port.cpp:13`) does not expose a Famicom 3D System peripheral. TopEmu's SMS SegaScope pipeline (`crates/top-core/src/sms/io.rs:156-162,571-574`, `crates/top-core/src/sms/bus.rs:657-661`, `crates/top-session/src/video/anaglyph.rs:7-155`) latches `picture_eye` at `(0, 0)` (with opposite polarity `0 => Right, 1 => Left`) and pairs eyes within `MAX_EYE_AGE_FIELDS = 4`.

## How it could be settled

Scope `HVC-032` TRS tip/ring waveforms against DA-15 pin 11 (`OUT1`) and composite video VSync on a Famicom with `HVC-031` glasses, measuring shutter optical transmission with a photodiode during VBlank toggles, mid-frame toggles, and prolonged static `OUT1`.

## Current implementation choice

Latch live `shutter_eye` on `$4016` `OUT1` commit (`0 => Left`, `1 => Right`, inverted relative to SMS SegaScope), snapshot `picture_eye` at active-picture start `(line 0, dot 0)`, pair opposite eyes within `MAX_EYE_AGE_FIELDS = 4` in `top-session` presentation so static `OUT1` falls back cleanly to 2D, and disallow concurrent `OUT1`-conflicting devices on the single DA-15 slot until pass-through arbitration is modeled.
