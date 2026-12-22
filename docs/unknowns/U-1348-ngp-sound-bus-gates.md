---
system: ngp
component: "Sound bus gates"
question: "Which CPU writes reach the PSG and what state resets or freezes?"
impact: high
impact_note: boot and sample playback
---
# U-1348 — Neo Geo Pocket sound bus and gate control

- System: `ngp`
- Component: TLCS-900/H and Z80 sound interface
- Impact: **high**

## Question

Which TLCS and Z80 writes reach the PSG under each configuration of `$B8` and `$B9`, what do the PSG and control addresses return on reads, and which state resets or freezes on a control transition?

## Why it matters

Boot audio and sample-heavy games rely on changing sources and handing sound control between the processors.

## What the references say

See [T6W28 note 8 and references](../../crates/top-psg/src/t6w28.rs#behaviour-and-quirks). ares accepts writes from both CPUs and freezes oscillator state in DAC mode (`single-source (ares)`). Mednafen rejects writes with PSG disabled, resets it on disable, and restricts TLCS PSG writes to periods with the Z80 stopped. MAME mutes with continued PSG stepping and sends both TLCS PSG addresses to the right port under its TLCS gate. RACE checks similar gate bytes and couples both controls to sound-CPU start/stop. Ares gives zero for Z80 memory reads at the PSG addresses. MAME's TLCS I/O shadow can read back writes. Neither is a measured bus result.

## How it could be settled

Write a distinctive tone or attenuation from each CPU under every gate combination. Observe stereo output after switching sources. Store read results and a Z80 execution counter in shared RAM. Probe the phase before and after each control transition. Test byte and word stores at the control registers with recognized and unrecognized values.

## Current implementation choice

The spec follows ares for admission, source selection, paused oscillator state and independent Z80 control. See U-1350 for direct DAC bus behavior and U-1351 for the analog routes.

SND2 (#1003) wires that choice into `System<Ngp>`. A main-bus write to `$A0`/`$A1` and a Z80 write to `$4000`/`$4001` reach the T6W28 at the tick their beat takes effect. When both land on one tick, the Z80 write is applied last. `$B9` never touches the PSG or the mixer. Neither the host Reset input nor a Z80 restart resets the chip, the source selector or the DAC holds, because no reference shows a coupling. Reads of `$A0..$A3` and `$B8` stay `$00`.
