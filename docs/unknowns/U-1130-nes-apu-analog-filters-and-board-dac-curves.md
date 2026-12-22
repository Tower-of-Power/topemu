---
system: nes
component: "APU analog path / mixer"
question: "What are the measured analog filter responses, resistor-ladder DAC step tolerances, and expansion-audio mix gains across HVC-001, HVC-101, NES-001, NES-101, and Dendy boards?"
impact: medium
impact_note: "board EQ presentation profiles and expansion-audio balance"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1130 — Board analog filters, per-step DAC non-linearity, and expansion-audio mixing balance

- System — `nes`
- Impact — medium
- Source keys and contract — Ricoh 2A03 APU specification (`crates/top-apu/src/lib.rs`), S-NES-APU #504, M-NES epic #353

## Question

What are the measured analog filter transfer functions, resistor-ladder DAC step tolerances, and cartridge expansion-audio mixing gains across production boards: Famicom `HVC-001` (RF audio path), AV Famicom `HVC-101` (`BU3270S` mixing stage), front-loader `NES-001` (NTSC and PAL-A/PAL-B), top-loader `NES-101`, and Dendy / `UA6527P` famiclones?

## Why it matters

The canonical integer mixer in `top-audio` needs a single deterministic DC-blocking stage and nonlinear Ricoh DAC curve (ADR-0005 §4), while hardware-authentic board presentation profiles in `top-enhance` and calibrated FDS/VRC6/MMC5/N163/Sunsoft-5B/VRC7 expansion balances depend on real per-board analog measurements rather than heuristic gain constants.

## What the references say

NESdev's APU Mixer documentation derives the standard nonlinear DAC curves (`pulse_out = 95.88 / (8128 / (p1 + p2) + 100)` and `tnd_out = 159.79 / (1 / (t/8227 + n/12241 + d/22638) + 100)`) from Blargg's measurements on a single front-loading `NES-001`, and documents a 90 Hz first-order HPF, 440 Hz first-order HPF, and 14 kHz first-order LPF for the NES audio path versus a 37 Hz first-order HPF into the RF modulator on `HVC-001` Famicom. ares (`f14ca405`: `ares/fc/apu/apu.cpp:20-23`) attaches fixed 90 Hz HPF, 440 Hz HPF, and 14 kHz LPF stages to all regions. Mesen2 (`b9fa69dd`: `Core/NES/NesSoundMixer.cpp:173-188`) evaluates the Ricoh nonlinear formulas with fixed linear gain multipliers for each expansion chip (`FDS * 20`, `MMC5 * 43`, `N163 * 20`, `Sunsoft5B * 15`, `VRC6 * 5`, `VRC7 * 1`) feeding `blip_buf` without console-specific analog filters. Hardware surveys report that `HVC-101` AV Famicom attenuates or distorts expansion audio differently from `HVC-001` due to its `BU3270S` summing stage, and stock `NES-001`/`NES-101` lack the Famicom pin 45/46 audio loop entirely.

## How it could be settled

Controlled sine-sweep, step-response, and individual DAC code recordings across `HVC-001`, `HVC-101`, `NES-001` (NTSC and PAL), `NES-101`, and a `UA6527P` clone under known resistive loads, plus matched expansion-cartridge recordings comparing Famicom pin 45/46 balance against `NES-001` expansion-port resistor mods.

## Current implementation choice

Canonical `top-apu` + `top-audio` output uses exact `u64` integer rational evaluation of the Ricoh DAC equations scaled to `32,767` (error `<= 0.5 LSB`), exact rational box-area integration onto the 48,000 Hz grid, and a single pinned fixed-point Q16 first-order DC-blocking HPF (`90 Hz` nominal, `a = 64,768 / 65,536`) whose integer state is serialized as machine state. Per-console analog EQ (`HVC-001` 37 Hz HPF, `NES-001` 90 Hz + 440 Hz HPF + 14 kHz LPF, `HVC-101` stage) lives in `top-enhance` presentation profiles. Stock `NES-001`/`NES-101` profiles do not mix cartridge expansion audio unless an explicit hardware-mod profile is selected.
