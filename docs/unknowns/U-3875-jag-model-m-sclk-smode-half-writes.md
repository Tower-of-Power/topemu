---
system: jag
component: "Jerry synchronous serial"
question: "What does a word write to the upper half of `SCLK` (`$F1A150`) or `SMODE` (`$F1A154`) do?"
impact: low
impact_note: "Model M does it when a cartridge skips the startup animation"
filed_from: "[Jaguar hand-over specification](../specs/jag/cartridge-handoff.md) (issue #791)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3875 — Word writes to the upper half of SCLK and SMODE

## Question

What does a word write to the upper half of `SCLK` (`$F1A150`) or `SMODE` (`$F1A154`) do?

## Why it matters

The Model M console ROM makes these two writes early in its start. When a cartridge sets bit 0 of its
flags long, nothing repeats them as long writes, so their effect is the sound clock the cartridge gets.

## What the references say

Model M writes the word `$0004` to `$F1A150` and `$0015` to `$F1A154` (observed in Virtual Jaguar at
`128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`, NTSC and PAL). On the normal path it later writes the longs
`$00000013` and `$00000015` to the same registers. Series K makes no such word writes. The registers
use the low half of the long.

The [Jerry specification](../../crates/top-jerry/src/lib.rs), note 16, says that a 16-bit write to either
half of a sample register reaches the register, from Virtual Jaguar alone. Whether the clock and mode
registers do the same is not stated, and no manual page read for the specification covers it.

## How it could be settled

On a console, write a known long to `SCLK`, then a word to `$F1A150`, and measure the frame rate from the
serial interrupt. Repeat with `SMODE` and look at whether the port still runs.

## Current implementation choice

The open ROM writes both registers as longs, so it does not depend on the answer. The emulator's
behaviour for these two writes was not examined here.
