---
system: nes
component: "Mapper `73` (Konami `VRC3`)"
question: "What does the `VRC3` do on a write to `$E000-$EFFF`, on which `M2` cycle after a control write does it first count, and what does a console reset do to its IRQ unit?"
impact: low
impact_note: "one known game; a one-cycle IRQ offset or a stray IRQ after reset at most"
filed_from: "[VRC3 board specification](../../crates/top-cart/src/nes/tier2/vrc3.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3470 — VRC3 undocumented corners

- System — `nes`
- Impact — low

## Question

1. Does a write to `$E000–$EFFF` have any effect?
2. A control write with the enable bit set loads the counter. Does the `M2` cycle of that write already
   count, or does the count start with the next cycle?
3. What happens to the counter, the enable bit and a pending IRQ when the console is reset?

## Why it matters

A write to `$E000–$EFFF` matters only to software that does it, and none is known. The first counted cycle
moves the first IRQ after a control write by one CPU cycle; later periods do not depend on it. A counter
that runs on through a reset could raise an IRQ before the game has set up its handler.

## What the references say

- The [NESdev wiki page for VRC3](https://www.nesdev.org/wiki/VRC3) (revision `21300`) lists registers in
  every 4 KiB block of `$8000–$FFFF` except `$E000`, and does not mention that block. It says that the
  counter is reloaded by the control write and counts each CPU cycle, without the phase. `consensus` for
  the registers, silent on the three questions.
- The [VRC3 pinout](https://www.nesdev.org/wiki/VRC3_pinout) (revision `12421`) shows no reset input, so
  the chip can see a console reset only as a pause of `M2`. `hw-measured`.

## How it could be settled

On a cartridge with this chip: write to `$E000` with a running and with a pending IRQ and compare; load a
short latch value and measure the number of cycles from the control write to the falling edge of `/IRQ`;
press reset with the counter running and watch `/IRQ`.

## Current implementation choice

`TopEmu policy`, the same as on the other boards with an `M2` counter: a write to `$E000–$EFFF` is ignored,
the cycle of the control write is counted, and a console reset returns the IRQ unit to its power-on state.
The PRG bank latch survives the reset.
