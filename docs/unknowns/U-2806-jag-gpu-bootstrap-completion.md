---
system: jaguar
component: "Coprocessor reset"
question: "Does a retail board hold the GPU, OP and blitter locked after reset, and can software observe it during an ordinary start?"
impact: low
impact_note: "no lock is modelled, as in both references."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2806 — GPU reset lock on real boards

- System — `jaguar`
- Impact — low
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), note 5

## Question

Does a retail board hold the GPU, Object Processor and blitter locked after reset, and can
software observe the difference during an ordinary start?

## Evidence

The [Jaguar Technical Reference Manual, revision 8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf)
p. 133 describes a lock set by reset, with GO executing from a fixed ROM address, and says the
mechanism is not documented further. Virtual Jaguar and MAME model no lock when they run the
unmodified console ROM (consensus).

## Current implementation choice

No lock. The GPU resets stopped with normal host access, and the OP and blitter are available.
The console ROM's own cartridge check runs unchanged and decides acceptance. This unknown does
not block implementation.

## How it could be settled

Passively observe an ordinary stock startup and record the first host access to the GPU.
