<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1456 — MindLink sensor word range, trigger bit and handshake

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

What are the real MindLink position range, trigger threshold and pin-1 handshake timing? Stella's word format (position clamped 0x0B00–0x6500, trigger as bit 15 from a host button, power-on word 0x2A00, LSB-first, next bit presented when pin 1 reads high on an SWCHA write) is inherited from z26, not measured from surviving MindLink hardware.

## Why it matters

MindLink support is level B (plan D9). If the clamp/trigger values are wrong, the two known MindLink titles (Telepathy, Bionic Breakthrough) mis-trigger calibration/start.

## What the references say

Single-source (Stella, via z26): MindLink.hxx constants and MindLink.cxx transfer logic. The header comments tie the ranges to title-specific thresholds (06-22-84 vs later) without a hardware citation. No other reference read implements MindLink.

## How it could be settled

Find surviving MindLink hardware or factory documentation (Atari Museum material cited by Stella); capture pin behaviour with a logic analyser driven by a test ROM performing the SWCHA-write handshake, or settle from service documentation.

## Current implementation choice

Adopt the Stella/z26 convention meanwhile (io.rs §10), tagged single-source (Stella).
