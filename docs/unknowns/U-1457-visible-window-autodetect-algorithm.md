---
system: a2600
component: "Visible window"
question: "Decided by ADR-0020 — three-field lock, one-line tolerance and eight-field hysteresis."
impact: medium
impact_note: window jumping/cropping on every title
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1457 — Visible-window auto-detection lock/hysteresis algorithm (plan D4)

- Status — Decided by [ADR-0020](../adr/0020-atari-2600-family.md) on 2026-12-17
- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 I/O specification (`crates/top-a2600/src/io.rs`), M-A26 epic #317

## Question

Which VSYNC pulses end a field, and when should a change in visible extent move the presentation window?

## Why it matters

A window that tracks every change can jump from frame to frame. A fixed window can crop a menu or a new display mode. ADR-0020 fixes the timing and presentation policies separately.

## What the references say

The [I/O header](../../crates/top-a2600/src/io.rs) §14 cites each implementation. Stella cuts on a qualified fall, uses a conditional 51-count timeout and locks a fixed window after startup. Gopher2600 cuts at the following wrap, falls back at 350 lines and adapts the crop with a three-frame pending counter. MAME uses fixed geometry. Each algorithm is single-source. The shared requirements are stable framing, tolerance of absent VBLANK and ignoring unsynchronised fields for detection. Plan D5 gives calibrated catalogue data priority.

## Verification

Use synthetic guests with fixed 262/312 lines, variable lengths, absent VBLANK, missing VSYNC and mid-game layout switches. Check acquisition on the third match, stability against one-line jitter and movement on the eighth sustained match. Forced fields must clear pending votes without moving the window.

## Current implementation choice

Cut on the fall of a VSYNC pulse of at least one line, but not before the 20th horizontal wrap after another one. Force a marked cut at 675 wraps since the previous cut unless the same boundary has a qualifying fall. Physical receiver lock thresholds remain open in [U-1411](U-1411-tia-vsync.md).

User crop takes precedence over a calibrated absolute catalogue window, then automatic detection. Start with line 23 and height 228 for the 60 class or line 32 and height 274 for the 50 class. Follow the unblanked picture extent, using non-black pixels if VBLANK never asserts. Lock after three consecutive matching complete aligned fields. Ignore shifts within one line at both edges. Require eight consecutive matching candidates to move farther. The window never changes the console clock or field cut.
