---
system: a8
component: "CX85 numerical keypad"
question: "What are the idle code at power-on and the debounce and reacquisition timings when keys overlap?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Controller peripherals](../../crates/top-a8/src/controller_peripherals.rs) (issue #1837)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3376 — CX85 rollover timing

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — What are the idle code at power-on and the debounce and reacquisition timings when keys overlap?

**Why it matters** — Software that samples the controller's raw inputs can
observe differences from the compatibility profile.

**What the references say** — The Atari CX85 Technical Reference Notes describe first-key priority and a ready-high interval before rescanning; Altirra’s hardware manual reports inconsistent reacquisition. Altirra 4.40 takes the latest press and deasserts ready on any release.
See the numbered references in the controller specification.

**How it could be settled** — Capture pins 1–6 from power-on through overlapping presses and releases for multiple keypad revisions. Include three-key chords and vary the release order.

**Current implementation choice** — Use Altirra input event semantics, retaining the last presented code.
