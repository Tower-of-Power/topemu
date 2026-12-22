---
system: md
component: "MD VDP debug register"
question: "How does the VDP debug/test register at $C0001C behave on each VDP revision (YM7101, FC1001, FC1004, FF1004, T9N13BF, TC6158AF, FJ3002, FQ8007)?"
impact: medium
impact_note: "Overdrive 2-class effects fail per-revision"
---
# U-0003 — VDP debug registers: unresolved effects and revision matrix

- System: `md`
- Component: MD VDP debug/test ports `$C00018` / `$C0001C`
- Impact: **high** — reference 364 records one Aftermarket normal-play debug stop;
  Overdrive 2 also exercises electrical and phase-dependent behaviour.
- Status: narrowed 2026-12-07; the spec (`crates/top-vdp/src/ports.rs`)
  defines register-0 subset `$7FC0`, neutral selector settings, strict
  boundaries and HACK-0011.

## Question

Which register-0 effects and transient timings vary across YM7101, FC1001,
FC1004, FF1004, T9N13BF, TC6158AF, FJ3002 and FQ8007? In particular:

- Bits 0,2,4,15: no absence-of-effect proof; not safe no-ops.
- Bits 1,3,5: boot/DMA/address hazards reported, exact mechanism unresolved.
- PSG override: selected-volume behaviour documented, exact DAC levels,
  transition timing and revision applicability not established here.
- Sprite freezes: exact phase-dependent buffer reads/writes; the simple
  label "hide sprites" is insufficient.
- Debug selector: reset state, readback and nonzero-register behaviour.
- Data-bus write glitches and unstable plane AND/CRAM corruption by die.

## Why it matters

Hash `ec69c4bfbaf3325d9bbdaac0e5da7d470c31bdb2` originally stopped with
`debug_mode` at field 1100 (reference 364). The focused replay recorded selector 0,
word `$3B3B`, Z80 writer PC `$3B04` at the disabled-hypothesis stop.
The normal replay completed 1102 fields. This identifies the write and the
omission it requires; it does not measure the effects of those bits on silicon.

## What the references say

- [**Kabuto v1.5 hardware notes**](https://plutiedev.com/mirror/kabuto-hardware-notes),
  Debug register bits, Debug register write glitches, Plane masking instability:
  the MD1-class layer controls, sprite-buffer freezes and electrical hazards
  already cited by the spec. Confidence: `hw-measured` for the stated MD1-class
  observations, `unknown` for exact per-die timing. Dashes at 0,2,4,15 do not
  prove these bits inert. Bits 1,3,5 have observed hazards; ignoring them is
  knowingly incomplete. PSG discovery is attributed to others (`single-source`).
- [**Plutiedev, VDP debug port**](https://plutiedev.com/vdp-debug), general
  remarks and register-0 bits 8–6,11–9,14–12: register selection through
  `$C00018` bits 11–8, writable registers 0–7, readable register 15;
  bit 9 clear leaves PSG normal, so 11–10 alone are neutral; bit 9 set
  selects a channel-volume override. Confidence: `single-source`; not a
  revision matrix or proof that writing neutral values is glitch-free.
- [**SpritesMind, VDP Debug Register**](https://gendev.spritesmind.net/forum/viewtopic.php?t=1206),
  tristanseifert, 2012-07-27 07:06, original test on Model 1 VA5 NTSC with
  and without Sega CD: coarse display/sprite/address/PSG effects.
  Confidence: `hw-measured` for that board and those observations. The
  description "PSG disabled" is not proof every channel selector mutes;
  Kabuto/Plutiedev's selected-volume interpretation is more specific.
- **Prior repository research** (`docs/research/docs-census.md`, §6.5/§12,
  and the VDP spec) supplied MD1 debug behaviour but no per-revision matrix.
  No emulator source was opened in the 2026-12-07 pass.

- **Forced layer over the backdrop, 2026-12-22 (issue #188)** — ares, BlastEm and
  the Nuked-MD netlist agree that the backdrop is not part of the AND: a forced
  layer shows alone where the backdrop would win. Confidence: `consensus`; the
  rule is in `crates/top-vdp/src/ports.rs`. Still divergent: with register `$01`
  bit 6 clear, the netlist selects the forced layer and ares shows the backdrop.

## How it could be settled

On identified MD1/MD2/Genesis-3 dies, run an original bit/selector sweep with
raw writes, writer PC, timing, slot counts, video, audio and CRAM checksums
recorded. Exercise DMA, boot, data-port access and addressing for bits 1,3,5;
visible raster alone cannot prove harmlessness. For PSG use unequal fixed
channel attenuations and exercise all four selections with bit 9 on/off.
For the display-disabled case, force each layer with `$01` bit 6 clear and
capture the active area. For sprite freezes set/clear during producer and consumer phases separately.
Repeat neutral writes while changing external bus residue. Store only program
hashes and synthetic-test observations in the repository. No such test was
executed in this research task.

## Current implementation choice

The machine latches the debug selector independently of register 0. Writes
to other selected registers stop. Register 0 retains all 16 bits and routes
the PSG bits to the integrated PSG. Inactive selectors leave the PSG normal.
Strict mode stops before sampling the active volume override because its
quantitative behaviour is unresolved.

In normal Mode 5 / 64 KiB play on the early profile,
[HACK-0011](../hacks/HACK-0011-md-vdp-debug-unresolved-bits.md) omits
the effects of mask `$803F`, including bits 0/2/4/15. Disabling it stops the
affected write. HACK-0009 independently covers the layer-forcing approximation.
Selector readback, electrical transients and exact sprite-freeze timing remain open.

The partial-column VSRAM question is unrelated: see U-0113.
