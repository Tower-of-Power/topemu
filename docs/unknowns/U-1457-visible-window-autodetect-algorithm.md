<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1457 — Visible-window auto-detection lock/hysteresis algorithm (plan D4)

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

Separating reference behaviour from project requirements. References (io.rs §14): Stella qualifies VSYNC after 2 line-boundary callbacks, cuts at its falling edge, forces a fallback by a conditional >50-line timeout, auto-detects layout at startup then locks a fixed window (23 lines after VSYNC end / 228 high NTSC, 32/274 PAL). Gopher2600 validates at deassertion (≥2 scanlines by default), cuts at the next line boundary, falls back to natural flyback at 350 lines, AUTO-detects NTSC/PAL only in a startup stability window (strict >302 test), and adapts its window with a 3-frame pending counter whose commit has no VSYNC gate (candidate collection does). MAME fixes geometry per driver (±3-line height tolerance). Project requirements (plan D4) still to fix: the numeric floor (minimum qualifying pulse) and ceiling (maximum-line fallback), and the window lock/hysteresis algorithm.

## Why it matters

A jumping or wrongly cropped window is user-visible on every title; a too-sticky window crops games with legitimately variable frames (menus, mode switches). Plan D4 mandates a floor, a fallback ceiling, detection with locking and hysteresis, but does not fix the constants or algorithm; the family ADR (#366) owns them.

## What the references say

Each reference's convention is documented in io.rs §14.3 with file:line. Consensus exists only on requirements: ignore non-VSYNC frames, do not jump on a constant guest, tolerate no-VBLANK guests, catalogued window outranks detection (plan D5).

## How it could be settled

Family ADR #366: fix floor/ceiling constants (confirm or replace Stella's interim 2-line qualification, falling-edge cut and conditional >50 timeout). Session-cut research: implement the detector behind the catalog override, then test against a corpus of synthetic guests (fixed 262/312, variable counts, no-VBLANK, mid-game layout switches) measuring window stability; pick frame-count/hysteresis from those results and record them here.

## Current implementation choice

Contract meanwhile: console standard from catalog/user (never line counting alone); frame cutting per Stella's interim rules (io.rs §14.1 item 80a); visible window via a locked, hysteresis-bound detector with user override (io.rs §14.2 item 85). Floor/ceiling constants and algorithm parameters open, owned by ADR #366.
