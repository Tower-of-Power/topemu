---
system: nes
component: "FDS audio modulator & `$4094–$4097`"
question: "Does `$4085` reset mod-table phase, how does `$4087.6` force carry, does `$4087` reload the mod envelope timer, and what do `$4094–$4097` return?"
impact: low
impact_note: "silicon audio test ROMs and advanced chiptune modulation effects"
filed_from: "Famicom Disk System research (#853)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1166 — FDS audio modulator silicon edge cases (`$4085` phase reset, `$4087.6`, `$4087` envelope reload, `$4094–$4097`)

- System — `nes`
- Impact — low
- Source keys and contract — Famicom Disk System (`crates/top-cart/src/nes/fds.rs`), S-NES-FDS #853, M-NES epic #353

## Question

On `RP2C33` / `RP2C33A` silicon, does writing `$4085` reset the low bit of the modulation table phase counter, what exact effect does `$4087` bit 6 (force carry out from bit 11 of the modulation accumulator) have on modulation clocking, does writing `$4087` reload the modulation envelope timer, and what are the exact bit layouts and open-bus masks of the undocumented readback registers `$4094–$4097`?

## Why it matters

Hardware-verifying FDS audio test ROMs, chiptune engines using rapid `$4085` bias updates or `$4087.6` high-rate modulation effects, and debugger state inspection depend on exact modulator phase and debug-register semantics.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/FDS/ModChannel.h:29-47`, `Core/NES/Mappers/FDS/FdsAudio.cpp:66-86,120-131,173-174`) does not reset `_modTablePosition` on `$4085` writes, does not reload the modulation envelope timer on `$4087` writes, leaves `$4087.6` as an unimplemented TODO comment (`FdsAudio.cpp:173-174`), and does not implement `$4094–$4097`. ares (`f14ca405`: `ares/fc/fds/audio.cpp:113-134,181-195`) reloads the modulation envelope timer on `$4087` writes (`audio.cpp:194`), and likewise omits `$4085` phase reset, `$4087.6`, and `$4094–$4097`. NESdev Wiki documents `$4087.6` as forcing a carry from bit 11 of the modulation accumulator and lists `$4094–$4097` as internal readbacks (`$4094` mod counter × gain, `$4095` mod counter increment, `$4096` current wavetable sample, `$4097` mod counter).

## How it could be settled

Run targeted silicon readback probes on `RP2C33` / `RP2C33A` reading `$4094–$4097` while stepping `$4085`, `$4087.6`, `$4087`, and `$4088`, recording exact bit widths, sign encoding, and timing relative to `M2`.

## Current implementation choice

Follow Mesen2 (`b9fa69dd`) as the Stage 1 baseline (no `$4087` modulation envelope timer reload; `$4085` updates `mod_counter` and `mod_output` without touching `mod_table_pos`; `$4087.6` and `$4094–$4097` remain unimplemented pending bench confirmation).
