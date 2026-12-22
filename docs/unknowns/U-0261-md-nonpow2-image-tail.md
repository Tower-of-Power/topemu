---
system: md
component: "ROM loader / cartridge decode"
question: "Padded power-of-two mirror or whole-image modulo above twice a non-power-of-two size?"
impact: low
impact_note: tail reads of trimmed/homebrew images only
---
# U-0261 — Non-power-of-two image tail mirroring

- System: `md`
- Component: ROM loader / cartridge decode
- Impact: **low** — only reads above twice the size of a trimmed or homebrew non-power-of-two image observe the difference
- Source keys: BlastEm power-of-two buffer mask and jgenesis mirror padding (`single-source` each).

## Question

On a real board carrying a non-power-of-two image, what does a read above twice the image size return: the padded power-of-two buffer mirrored (so the image head repeats inside the first padded period), or the whole image repeated by modulo?

## Why it matters

Both rules agree for every power-of-two image and for all reads below twice the size, so ordinary titles cannot distinguish them. Large homebrew and trimmed dumps read high banked pages, where the wrong rule returns the wrong bytes with no error.

## What the references say

- **BlastEm** — the linear mask is the nearest power of two minus one, which mirrors a power-of-two-padded buffer (`single-source`).
- **jgenesis** — tiny images are mirror-padded to a power of two before probing (`single-source`).
- **Whole-image modulo** — the reference 130 draft's chosen default; it coincides with both references except in the tail above twice the size (`single-source`).

## How it could be settled

Program a non-power-of-two image (for example 3 MiB) onto a flash board with a known byte pattern past the end, then read banked pages above twice the size on hardware and compare against both rules.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
