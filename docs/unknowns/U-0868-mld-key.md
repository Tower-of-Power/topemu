---
system: mld
component: "Video key and faders"
question: "How do border, equal colours, intensity and near-black transitions affect the key and two transfer curves?"
impact: medium
impact_note: "keying errors can hide parts of the HUD"
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0868 — Mega LD Video key and faders

- System — `mld`
- Impact — medium
- Source keys and contract — [video](../../crates/top-core/src/mld/video.rs) and [audio](../../crates/top-core/src/mld/audio.rs) and P0

## Question

How do border, equal colours, intensity and near-black transitions affect the
key and two transfer curves?

## Why it matters

Using RGB alone can punch holes in a solid HUD or hide a picture behind the
backdrop.

## What the references say

R:2113–2161,3173–3180,3274–3319 and V dac.cpp:1–55,68–109 (single-source, ares)
select a weight by origin and report an unmodelled I19.0 effect near LD black.
Pioneer ARP2757 pp. 106, 111–112 (official) does not give a per-code curve. The
hardware result is `unknown`.

## How it could be settled

Overlay identical-colour backdrop, plane and sprite patches on calibrated ramps.
Include borders, display disable and both intensity operators. Sweep I19.0 and
each six-bit level, recording edge location, response on both directions of
black transition and H40 displacement.

## Current implementation choice

Use the pin’s origin classification, independent faders and empirical aperture.
Store I19 without introducing a guessed threshold. R1 is a spec only. No hack
added.
