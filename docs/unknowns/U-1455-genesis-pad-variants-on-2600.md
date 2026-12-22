---
system: a2600
component: "Mega Drive pad"
question: "Which pad variants deliver B+C on a 2600 (pin 7 fixed +5 V), and does C survive per-frame paddle dumping?"
impact: low
impact_note: "two-button homebrew on real pads"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1455 — Mega Drive pad variants and C-button readability on a 2600

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

Which Mega Drive pad variants (3-button, 6-button, third-party mux chips) actually deliver directions + B (pin 6) + C (pin 9) on a stock 2600 whose pin 7 is fixed +5 V and pin 5 is a paddle input, and does C remain readable when the guest dumps the paddle ports every frame (paddle-style polling)?

## Why it matters

Two-button homebrew relies on C via INPT1/3. If some pads power their mux from pin 5 (absent on a 2600) or lock up with pin 7 held high, C (or everything) silently fails on real hardware; forum reports claim exactly this for some six-button/third-party pads.

## What the references say

Stella and Gopher2600 model the well-behaved pad: B on pin 6, C ground-when-pressed on pin 9 against VCC idle, pin 5 held high (Genesis.cxx:21-27 startup wiring; Gopher gamepad.go writes INPT directly with no RC, Stella goes through the RC node — io.rs §7 item 32a). Whether a real pad's pin-5 supply/mux behaviour matches that idealisation is variant-dependent and unmeasured. Forum/hardware reports (VOGONS, AtariAge) say pin-7-high select leaves only directions+B+C reachable (A/Start/X/Y/Z/Mode unreachable) and that some 6-button/third-party pads stop responding on a 2600 — single-source, confidence low. No reference models per-variant breakage.

## How it could be settled

Hardware-lab session with named pad variants (official 3-/6-button, common third-party) on a 2600: test directions/B/C, including under per-frame VBLANK D7 dumping; record which pads lock up and whether C survives dumping.

## Current implementation choice

Model the well-behaved pad meanwhile (io.rs §7); document that A/Start/X/Y/Z/Mode are unreachable without rewiring. Per-variant failure, if confirmed, is presented as hardware incompatibility, not emulated per-pad.
