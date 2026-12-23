---
system: gb
component: "MBC3 real-time clock"
question: "What do the MBC3 clock counters, latches and sub-second divider hold when the battery is first connected?"
impact: low
impact_note: "A game that reads the clock before setting it on a new or drained cartridge sees these values."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3690 — MBC3 clock contents at first power

**Question.** What do the MBC3 clock counters, latched registers and sub-second divider
hold when the battery is first connected, before software sets the clock? Is the day carry
or HALT bit set, and does the result vary between MBC3 revisions?

**Why it matters.** A cartridge with a new or drained battery has no saved clock. Software
that latches and reads the clock before writing it can see the initial counters, a set
carry flag or a stopped clock.

**What the references say.** The sources cited in the
[MBC3 header](../../crates/top-cart/src/gb/mbc3.rs) describe the masks, rollover and latch
of a running clock. That header records no measurement of the contents at first power.

**How it could be settled.** On each MBC3 revision, remove the battery long enough to
discharge the clock supply, reconnect it, then run a program that latches and dumps the
five registers before any clock write. Repeat to separate fixed values from random ones.

**Current implementation choice.** Start every counter, latch and the divider at zero, with
the clock running and the carry clear.
