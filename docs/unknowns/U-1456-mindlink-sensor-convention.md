---
system: a2600
component: "MindLink"
question: "Are the Stella/z26 position range, trigger bit and handshake the real sensor values?"
impact: low
impact_note: two unreleased titles
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1456 — MindLink sensor word range, trigger bit and handshake

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

What are the real MindLink position range, trigger mechanism and pin-1 handshake timing? Settled from the reference implementation (io.rs §10): LSB-first, present-step on each SWCHA write only while the effective pin 1 is high, no wrap at bit 16 (mask runs out; only a host reload restarts), bit 15 explicitly NOT original hardware in Stella (host mouse-button addition). Still inherited from z26, not measured: the position clamp (0x0B00–0x6500), power-on word 0x2A00, and any real trigger threshold.

## Why it matters

MindLink support is level B (plan D9). If the clamp/trigger values are wrong, the two known MindLink titles (Telepathy, Bionic Breakthrough) mis-trigger calibration/start.

## What the references say

Single-source (Stella, via z26): MindLink.hxx constants and MindLink.cxx transfer logic. The header comments tie position thresholds to title-specific calibrations (06-22-84 vs later) without a hardware citation, and the code itself labels the bit-15 trigger a host addition absent from original hardware. No other reference read implements MindLink.

## How it could be settled

Find surviving MindLink hardware or factory documentation (Atari Museum material cited by Stella); capture pin behaviour with a logic analyser driven by a test ROM performing the SWCHA-write handshake, or settle from service documentation.

## Current implementation choice

Adopt the Stella/z26 transfer mechanics (no-wrap, reload-on-host-word, pin-1 gating) meanwhile (io.rs §10), tagged single-source (Stella); bit 15 is currently a host-mapping choice, not a hardware trigger claim.
