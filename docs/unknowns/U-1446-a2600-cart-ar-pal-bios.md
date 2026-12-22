---
system: a2600
component: cartridge
question: "What SHA-1 corresponds to the PAL firmware known by MD5, and which other BIOS variants suit stock AR?"
impact: high
impact_note: "A strict per-region firmware registry needs stable content identity."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1446 — PAL Supercharger BIOS digest

- System — `a2600`
- Impact — high
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

What SHA-1 corresponds to the PAL firmware known by MD5, and which other BIOS variants suit stock AR?

## Why it matters

A strict per-region firmware registry needs stable content identity.

## What the references say

Gopher2600 ad4c8d5 validates PAL MD5 4a8c743396b8ad69d97e6fd3dd3e3132 (hardware/memory/cartridge/supercharger/bios.go:28–59,118–146). MAME c94e98d supplies an NTSC SHA-1 only (hash/a2600.xml:16476–16484). The supplied game archives did not have a standalone PAL loader. High confidence for the published identifiers.

## How it could be settled

Correlate a verified owner-supplied 2048-byte PAL image with the reference MD5, SHA-1 and BIOS waveform behavior.

## Current implementation choice

Use the published metadata. Treat the PAL SHA-1 as pending where the firmware registry requires SHA-1.
