---
system: saturn
component: "SCSP reset"
question: "Which SCSP registers, internal latches and sound RAM contents survive an SMPC warm reset or clock change, and how does the chip behave during its post-reset initialization window?"
impact: medium
impact_note: "driver re-initialization after SYSRES, CKCHG352/CKCHG320 or power-on"
filed_from: "[SCSP rule 19](../../crates/top-scsp/src/lib.rs) (issue #2847)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4871 — SCSP reset register values and sound RAM retention

## Question

When the SMPC resets the SCSP during `SYSRES`, `CKCHG352` or `CKCHG320`:

1. Does the 512 KiB sound RAM retain its contents across the reset, or
   does the clock-change reset interrupt DRAM refresh and lose it?
2. Which slot registers, DSP program/work memories (`MPRO`, `COEF`,
   `MADRS`, `TEMP`, `MEMS`, `MIXS`, `EFREG`), sound stack (`SOUS`),
   envelope attenuation/stage latches, LFO dividers, noise LFSR seed,
   MIDI divider phase and sample counter actually clear to fixed
   hardware values on `/IC` assertion?
3. What do main-bus or sound-bus accesses observe during the documented
   30 µs internal initialization window after reset release?

## Why it matters

Software calling the SMPC clock-change or system-reset commands can
expect sound RAM or SCSP registers either to be re-initialized or to
stay quiet until the sound driver reloads them. Two reference models
disagree on whether sound RAM survives a warm reset.

## What the references say

- Sega's [SCSP User's Manual](https://antime.kapsi.fi/sega/files/ST-077-R2-052594.pdf),
  ST-077-R2-052594, §1.2 and pp. 4–5, 35 (official), states that the
  SCSP requires roughly 30 µs after reset release to initialize its
  control registers (prohibiting accesses during that window), that
  software must initialize `MEM4MB` afterward, and that the 68EC000
  `RESET` instruction does not reset the SCSP. It does not publish a
  complete reset-value table for slot, DSP or internal state.
- Sega's [SMPC User's Manual](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf),
  ST-169-R1-072694, pp. 25–26 and 30–31 (official), documents that
  `SNDON` and `SNDOFF` control only the sound CPU reset line, while
  `SYSRES` and `CKCHG352`/`CKCHG320` reset VDP1, VDP2, SCU and SCSP and
  hold the sound CPU in reset. It warns that VDP1/VDP2 VRAM is lost on
  clock change and says work RAM survives, without stating whether
  sound RAM survives.
- Mednafen at `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`,
  `src/ss/scsp.inc:107–194` and `src/ss/sound.cpp:208–222`
  (single-source), clears all slot registers, DSP state, common
  registers, timers, DMA, MIDI, sound stack and interrupts on every
  SCSP reset, sets every slot envelope to `RELEASE` at attenuation
  `3FFh`, seeds the noise LFSR to `1`, sets each LFO counter to `1`,
  and clears sound RAM only on power-on (`powering_up == true`),
  retaining sound RAM on warm/SMPC resets (`SOUND_ResetSCSP`). It notes
  that the initial envelope state after reset still needs hardware
  verification.
- Ymir at `e12c8689a1fb8d85d679315abc815a6add9fd310`,
  `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:64–140` and
  `libs/ymir-core/src/ymir/sys/saturn.cpp:932–936` (single-source),
  clears all registers and sets slots to release/maximum attenuation
  similarly, but unconditionally zeroes sound RAM (`m_WRAM.fill(0)`)
  even on soft/clock-change resets (`Reset(false)`).

## How it could be settled

On identified NTSC and PAL boards, write known patterns to sound RAM,
slot registers, `SOUS`, `COEF`, `MADRS`, `MPRO`, `TEMP`, `MEMS`,
`EFREG`, timers and interrupt masks before issuing `SYSRES`,
`CKCHG352` and `CKCHG320`. Immediately after reset release (and after
the 30 µs window), read back sound RAM, readable SCSP registers, the
slot monitor (`CA`, stage, attenuation) and MIDI status flags, and test
whether sound RAM bytes survive across both `SYSRES` and clock changes.

## Current implementation choice

Follow Mednafen (plan D1): `Scsp::reset` (used for SMPC `SYSRES` and
clock-change resets) clears all registers, slot playback state (to
`RELEASE` at attenuation `3FFh`), LFO dividers, sound stack, DSP
memories and pipeline latches, timers, DMA, MIDI, interrupts and
`EXTS`, resets `noise` to `1` and `time` to `0`, and retains the 512
KiB sound RAM unchanged. `Scsp::cold_reset` additionally clears sound
RAM (and board power-on fills volatile RAM with the deterministic
ADR-0003 §9 power-on seed). `SNDON`/`SNDOFF` and the 68EC000 `RESET`
instruction leave SCSP state and sound RAM untouched. No 30 µs busy
lockout is enforced.
