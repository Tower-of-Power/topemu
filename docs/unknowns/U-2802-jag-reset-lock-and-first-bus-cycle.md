<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2802 — Reset interlock and first coprocessor bus cycle

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), S-JAG-SYS #537

## Question

What readback is observable during a normal stock reset, and on which controller edge can
the first OP and blitter transfers run?

## Why it matters

This affects ordering of initial GPU, Object Processor and blitter activity.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) and the board specification
document the reset interlock (official). The first-cycle alignment and readback remain
unmeasured.

## How it could be settled

Passively capture ordinary startup with stock firmware and a known-good retail cartridge.
Record reset, any readback issued by the stock firmware and the first visible GPU, OP and
blitter bus activity.

## Current implementation choice

Apply the reset gating described by the board specification. Leave the observed readback and
exact first eligible edge open.
