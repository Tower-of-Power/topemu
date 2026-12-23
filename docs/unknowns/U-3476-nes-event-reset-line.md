---
system: nes
component: "Mapper `105` (`NES-EVENT`)"
question: "Which parts of the `NES-EVENT` board does the lockout chip's reset line initialize, and what is the first state of `$A000` bit 4?"
impact: low
impact_note: "timer value between a reset and the first timer write"
filed_from: "[NES-EVENT board specification](../../crates/top-cart/src/nes/tier2/event.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3476 — NES-EVENT: what the reset line initializes

- System — `nes`
- Impact — low

## Question

The lockout chip's reset line initializes part of the board. Does it reach only the flip-flop of the PRG
lock, or also the counter and the IRQ request? What does `$A000` bit 4 hold at power-on?

## Why it matters

If the counter keeps its value, the timer can expire earlier after a reset in the middle of a run. If
bit 4 is 0 at power-on, a single write of 1 ends the PRG lock.

## What the references say

- The notes on the [NESdev wiki page](https://www.nesdev.org/wiki/NES-EVENT) (revision `23388`) say that
  the first 32 KiB are selected at power-on and at reset. They do not mention the counter.
  `single-source`.
- [Kevin Horton's study](http://kevtris.org/mappers/nes_custom/NES_EVENT.html) says that the lockout
  chip's reset line initializes some of the hardware, and that the cartridge does not work reliably on a
  console without a lockout chip. It does not list the parts. `single-source`.
- The first contents of the `MMC1` registers are a general question: see
  [U-1147](U-1147-nes-board-poweron-ram-and-latch-undefined-state.md).

## How it could be settled

Trace the lockout chip's reset output on the board. Or start the timer, press Reset, and measure the
time to the IRQ without another write to `$A000`.

## Current implementation choice

Power-on and reset engage the PRG lock and clear the counter and the request, on every console model.
Bit 4 is 1 at power-on. A reset does not change the `MMC1` registers.
