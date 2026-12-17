<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1457 — Visible-window auto-detection lock/hysteresis algorithm (plan D4)

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

What lock/hysteresis algorithm should turn the validated VSYNC/VBLANK stream into a stable visible window (first line, height)? References diverge: Stella fixes the window per detected layout at startup (23/228 NTSC, 32/274 PAL) and never re-detects; MAME fixes screen geometry per driver with a ±3-line height tolerance; Gopher2600 adapts continuously within extended bounds (NTSC 23–250, PAL 30–305), committing only after several consistent frames and never from non-VSYNC frames, with a non-black-extent fallback for guests that never drive VBLANK.

## Why it matters

A jumping or wrongly cropped window is user-visible on every title; a too-sticky window crops games with legitimately variable frames (menus, mode switches). Plan D4 mandates detection with locking and hysteresis but does not fix the algorithm.

## What the references say

Each reference's convention is documented in io.rs §14.3 with file:line. Consensus exists only on requirements: ignore non-VSYNC frames, do not jump on a constant guest, tolerate no-VBLANK guests, catalogued window outranks detection (plan D5).

## How it could be settled

Session-cut research: implement the detector behind the catalog override, then test against a corpus of synthetic guests (fixed 262/312, variable counts, no-VBLANK, mid-game layout switches) measuring window stability; pick frame-count/hysteresis from those results and record them here.

## Current implementation choice

Contract meanwhile: console standard from catalog/user (never line counting alone); visible window via a locked, hysteresis-bound detector with user override (io.rs §14.2 item 85). Algorithm parameters open.
