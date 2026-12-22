---
system: md
component: "Z80 interrupt / VDP"
question: "Can a VDP register mask the Z80 interrupt, or is the line asserted regardless?"
impact: low
impact_note: "drivers gate the interrupt with DI/EI"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0096 — Can a VDP register mask the Z80 interrupt?

- System: `md`
- Component: Z80 interrupt / VDP
- Impact: **low** — drivers gate the interrupt with DI/EI
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Do any VDP register bits, in particular the vertical-interrupt enable, mask the interrupt line that reaches the Z80, or is that line asserted on vertical blank regardless of those bits?

## Why it matters

Every core the spec surveyed asserts the Z80 line from the vertical-blank event and lets only the Z80's own IFF accept it. If a register bit does mask the pin, a driver that enables the 68000 interrupt and expects the Z80 line to follow will be wrong on hardware, and the converse too. The pulse *length* is [U-0099](U-0099-md-z80-vint-pulse-duration.md).

## What the references say

- **crates/top-z80/src/lib.rs §15.1 and §22 N-03** — Genesis Plus GX asserts `Z80.irq_state` whenever the VINT flag sets, separately from `reg[1]&0x20` gating the 68000 level-6 (`2499cd3:core/system.c:498-510`). jgenesis ties the line to "scanline == first VBlank line" (`vdp.rs:1901-1908`). No manual statement was found either way. Confidence of the core model: `consensus` that they do not mask. Hardware: `unknown`.
- **Same section, and docs/research/reviews/spec-z80-review-opus.md L10** — Exodus states that hardware tests show "the INT line is always asserted, regardless of the state of the vertical interrupt enable flag", with a TODO to reconfirm (`08f388f:Devices/315-5313/S315-5313_Ports.cpp:460-465`). Confidence: `single-source` lead, not settled.
- **crates/top-z80/src/lib.rs claim B-08** — Source of the line (VDP vertical interrupt, no acknowledge, a floating bus reads `$FF` so IM 0 matches `RST 38`) is `consensus`. The mask question is the open half of that claim.

## How it could be settled

The E-3 ROM from the Z80 spec, with a variant that toggles VDP register 1's vertical-interrupt enable (and the other interrupt enables) while a free-running Z80 counter timestamps interrupt entry. Store whether the Z80 still entered. One hardware run. The Exodus TODO is the same experiment.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-z80/src/lib.rs` §15.1): assert the Z80 interrupt from the vertical-blank event unconditionally. Only IFF gates acceptance. Do not gate it on the 68000 vertical-interrupt enable. The Exodus lead agrees and is not yet a measurement this project has re-run.
