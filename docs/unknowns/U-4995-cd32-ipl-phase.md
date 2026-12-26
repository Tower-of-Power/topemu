---
system: cd32
component: "Paula interrupt output"
question: "At which CPU clock does IPL change after an interrupt register write coincident with a hardware request?"
impact: medium
impact_note: "Interrupt acceptance at instruction boundaries and wake-up from STOP"
filed_from: "[CD32 machine](../../crates/top-machine-cd32/src/lib.rs) (#2967)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4995 — Paula interrupt output within a colour clock

The Amiga Hardware Reference Manual, chapter 7, specifies interrupt priorities
and masking. Motorola's MC68020 user manual §6.1.9 specifies two matching
samples. Neither specifies the phase of a CD32 register write relative to
the processor clock. A change one sample earlier can admit an interrupt
at a different instruction boundary.

The [Paula specification](../../crates/top-paula/src/lib.rs) records a
half-colour-clock delay for writes, from the pinned WinUAE revision
(`custom.cpp:3363-3480`, single source). There is no console trace of an
overlapping hardware request.

The model holds the preceding level for two processor clocks when a bus
write changes the encoded level. The second half uses the priority after
all sources have been sampled. A hardware request alone reaches the CPU
in the interrupt phase of the same step, as in ADR-0057 §4.

Measure IPL, the register address bus and CPU clock on a CD32 while a
Copper list sets and clears COPER around an audio interrupt. Vary the slot
of the write and compare the acknowledge address and the stacked PC.
