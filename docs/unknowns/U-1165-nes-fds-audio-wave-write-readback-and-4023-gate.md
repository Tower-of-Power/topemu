---
system: nes
component: "FDS audio `$4089.7` / `$4040` / `$4023.1`"
question: "Does `$4089.7 = 1` hold DAC output while advancing phase, how does `$4040–$407F` read back while playing, and does `$4023.1 = 0` halt clocking?"
impact: medium
impact_note: "mid-note wavetable reloads, live wave reads, and disk-I/O audio gating"
filed_from: "Famicom Disk System research (#853)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1165 — FDS audio `$4089.7` wave-write playback behaviour, `$4040–$407F` readback, and `$4023.1` clock gating

- System — `nes`
- Impact — medium
- Source keys and contract — Famicom Disk System (`crates/top-cart/src/nes/fds.rs`), S-NES-FDS #853, M-NES epic #353

## Question

On `RP2C33` / `RP2C33A` silicon, while `$4089` bit 7 (`wave_write_enabled`) is `1`, does the wavetable phase accumulator keep advancing while holding the DAC output latch or does phase advancement halt; when `$4089.7 == 0`, does reading `$4040–$407F` always return `wave_table[wave_position]`; and when `$4023` bit 1 (`sound_reg_enabled`) is `0`, are the internal FDS audio accumulators/envelopes halted and muted or only CPU register accesses gated?

## Why it matters

Sound drivers that reload waveforms mid-note without setting `$4083.7`, audio diagnostics that read `$4040–$407F` to observe live wave playback, and games that toggle `$4023.1` during disk I/O produce different pitch phase, readbacks, and DAC steps across these behaviours.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/FDS/Fds.cpp:270,394,467-468`, `Core/NES/Mappers/FDS/FdsAudio.cpp:39-55,69-76`) keeps advancing `_waveOverflowCounter` and `_wavePosition` while `$4089.7 == 1` while skipping `UpdateOutput()` (holding `_lastOutput`), returns `_waveTable[_wavePosition]` on `$4040–$407F` reads when `$4089.7 == 0`, and continues clocking `FdsAudio` while gating CPU register reads/writes when `$4023.1 == 0`. ares (`f14ca405`: `ares/fc/fds/audio.cpp:76-119,136-148`) halts phase advancement while `$4089.7 == 1` while continuing to update DAC output, always returns `waveform.data[addr & 0x3F]` on `$4040–$407F` reads regardless of `$4089.7`, and halts clocking + outputs `0.0` immediately when `$4023.1 == 0`. NESdev Wiki confirms that `$4040–$407F` reads return the live playback sample when `$4089.7 == 0` and that `$4089.7 == 1` holds the DAC output.

## How it could be settled

Run an FDS audio test program on `HVC-023` that enables `$4089.7` for a measured delay mid-note and checks phase continuity via `$4040` readback after clearing `$4089.7`, and toggles `$4023.1 = 0` while recording pin 46 output and subsequent `$4090`/`$4092` gain progression.

## Current implementation choice

Follow Mesen2 (`b9fa69dd`) as the Stage 1 baseline: hold DAC output while continuing phase advancement during `$4089.7 == 1`, return `wave_table[wave_position]` when reading `$4040–$407F` with `$4089.7 == 0`, and gate `$4040–$4092` register access while continuing audio clocking when `$4023.1 == 0`.
