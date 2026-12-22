---
system: md
component: "Light guns"
question: "What are the exact H/V-counter latch timing and position-readback semantics for the Menacer and Konami Justifier light guns? The Justifier level gate is specified; V7, V11 and TL-high button readback are still unmeasured on a Konami PCB."
impact: medium
impact_note: "latch timing unmeasured; original-PCB select cases open"
---
# U-0014 — Menacer / Justifier H/V latch timing and position readback

- System: `md`
- Component: Light guns
- Impact: **medium** — authored diagnostic exists; physical timing is unmeasured
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the exact H/V-counter latch timing and position-readback semantics for the Menacer and Konami Justifier light guns?

For Justifier, also settle acquisition control independently of optical timing:
is TL a global level enable, does reset history belong to each gun, and what
happens when TR changes at the same write that releases TL from reset?

For the Justifier, the I/O spec now requires a memoryless TL/TR level gate.
Still unmeasured on a Konami PCB: a TR change while TL stays low (spec vector
V7), a TL-low arm with no preceding TL-high (V11), and whether TL high
suppresses buttons or only the optical pulse.

## Why it matters

Light-gun support (VISION M9) has an authored software diagnostic, but no
calibrated original-gun capture. Passing the diagnostic does not establish
physical position error or cover every retail transaction. Lethal Enforcers
II's blue acquisition writes a three-step port sequence. A model that drops
its reset when TR changes on the last step never emits a position pulse, so
an on-screen shot is classified as a reload. The spec now requires the level
gate. Passing that contract still does not prove the Konami PCB.

## What the references say

- **docs/research/test-rom-census.md, §2.4 and §6 gap 4** — dedicated Menacer/Justifier test ROM: not found; emulator gun support is exercised only through commercial gun games (`unknown`).
- **docs/research/docs-census.md, §6.12** — Eke-Eke light-gun protocol document (2008), HV-counter latch via TH/INT2, citing the Menacer patent (`single-source` / `consensus` with Genesis Plus GX).
- **docs/research/docs-census.md, §12** — peripheral timing tolerances `unknown` (shared with the pad/multitap unknown).
- **Genesis Technical Overview 1.00 p. 17, via ../../crates/top-io/src/lib.rs R43 revision** — the external-interrupt timing diagram places the interrupt and the counter latch at the HL input's falling edge (`official`). The p. 35 "HL goes high" sentence contradicts it. The edge polarity is therefore settled; latch timing, pulse widths, position semantics and acquisition control remain the subjects of this unknown. Whether an edge with IE2 clear stays pending is [U-0173](U-0173-md-vdp-ext-pending-without-ie2.md).
- **Eke-Eke, Sega Genesis Lightguns, pp. 8–10, and the introduction** — TL is a level switch (0 enable, 1 disable/reset) and TR is a level select (0 blue, 1 pink). The published traces are Lethal Enforcers' two-write pairs. He states that the notes were not tested on hardware and that he has no information on the gun's internal circuit (`single-source`).
- **Ben Ryves, 18 and 29 April 2020** — a Light Phaser adaptor implements that level gate with multiplexers and plays both Lethal Enforcers titles on a stock Mega Drive. He credits Eke's notes. This is adaptor evidence, not a Konami PCB trace (`single-source`).
- **Konami, Lethal Enforcers II Sega CD manual, pp. 3–9** — pad in jack 1, blue gun in jack 2, pink gun chained from the blue gun; trigger, Start, and aim adjust. No TL/TR encoding (`official` for that booklet).
- **Shipped-software behaviour, not a hardware measurement** — LE1 SHA-256 `7ac1a9deb0d95cc2cffb0f7a47ddd831d4c3cc8f7013969a27665271bd2e9e0d` uses `$10 → $00` and `$30 → $20` (light-gun-trackpad-investigation.md). LE2 SHA-256 `aab816a2f433713eb4fc5377ae265341bd2c72bef9bc7fc41026425944a70ad3` uses `$10 → $30 → $00` and `$10 → $30 → $20` (prior discussion). The I/O spec records these as `single-source`. There is no `inferred` confidence level in `docs/process/CLEAN-ROOM.md`.

## How it could be settled

For the Justifier level gate and reset-history questions, capture TL, TR, TH
and /HL together on an original blue gun, with a repeatable optical stimulus.
Run `$10 → $30 → $00`, `$30 → $00`, `$10 → $30 → $20`, a TR-only change
while TL stays low (`$00` then `$20`), and a lone `$00` with no preceding
TL-high. A compatible adapter is a control; it cannot establish the Konami
circuit or the original gun's internal reset state. Also read D1/D0 while TL
is high, to see whether buttons are suppressed with the sensor.

Hardware-lab only for the latch: write a latch-readback ROM that displays the
latched raster position for a known CRT position (E1.7 cannot self-measure
this without a calibrated light source); drive it with a photodiode/LED
fixture at known scan positions and record latch error. Document route:
Eke's protocol document plus patent US5351969 to design the fixture.

## Current implementation choice

`crates/top-io` (prior discussion, reviewed in R3f). No hack is registered.

- The composition queries `Io::gun_targets(y)` and calls `Io::beam(x, y, at)` at matching active VDP dots. A hit needs exact `x`, and `y` equal to the pointer (Justifier) or within `GunTiming::menacer_lead` lines above it (Menacer, which signals on the eighth detection).
- The beam event is at the start of the target dot. `y` is the VDP's field line, so in interlace mode 2 a pointer has field resolution and the same target is hit in both fields.
- The TH pulse starts `GunTiming::transport` ticks after the beam event and lasts `GunTiming::width`. Both are profile parameters with no measured value. The pulse is persisted in state.
- /HL is the FC1004 wired-OR of Control bit 7 with resolved TH and RINT with RRDY; the falling edge goes to the VDP, which owns HV capture, IE2 and acknowledge (U-0173).
- Menacer reset classes: TR low with TL high held for at least `GunTiming::long_reset` selects button sensing, TL low held for `short_reset` resets the count. Both thresholds are unmeasured.
- Justifier acquisition now follows the I/O spec's TL/TR level gate in `Guns::justifier_command`: TL low enables the gun selected by post-write TR, including `$10 → $30 → $00` for blue. No optical timing quantity changed and no hack is registered. The level gate's unmeasured PCB cases remain open here.


## 2026-12-07 software compatibility follow-up

The headless investigation in
light-gun-trackpad-investigation.md
found valid Justifier position delivery in Lethal Enforcers, including an
on-screen gameplay shot versus offscreen reload. It also found a separate
Menacer acquisition question, with owner image SHA-256
`7f6f00dbe774cee92cb91d0f1d26e898a199e5a5a8b77bf199a1b7f8a0d44b7b`:
the six-game menu reads the trigger but receives no position reads with
M3 and IE2 enabled in the observed window. At field 1100 its writes are
`$FF → $DF → $FF → $DF`, button read `$D2`, then `$FF → $CF`; the final command
lasts until the next field. This is an emulator observation, **not** a hardware
measurement or a new timing spec.

`Guns::target` currently requires TR high and non-button mode for Menacer;
`menacer_command` classifies a command from TL on TR falling and applies it on
TR rising. Those rules suppress detection during this transaction's active
raster. Does a short reset start acquisition while TR remains low, and when
is TL's command class sampled? Does long button sensing inhibit optical
acquisition? Research those questions independently against the existing Eke
protocol document and patent, then update the spec before changing the core.
The host tap fix leaves these choices unchanged; no unregistered compatibility
hack was added.

## Authored diagnostic (2026-12-07)

[`testroms/gun`](../../testroms/gun/README.md) now provides an authored 68000
cartridge displaying raw port-2 phases, button states, external-IRQ evidence,
consecutive latched/live HV samples, shot/reload counters and an eight-hit trail.
Its headless test feeds synthetic gun inputs and checks RAM through the debug
API, including the text tiles written to the VDP. This supplies a reproducible
software diagnostic; it does not settle optical latency, pulse widths, retail
Menacer reset semantics or physical trackpad input delivery. No new hardware
confidence level or timing constant follows from its passing software tests.

## LE2 Justifier reset/selection follow-up (2026-12-07)

le2-justifier-probe.md identifies an
acquisition failure **before** optical pulse generation for owner image SHA-256
`aab816a2f433713eb4fc5377ae265341bd2c72bef9bc7fc41026425944a70ad3`.
LE2 blue writes `$10 → $30 → $00`; the then-current single `Guns::acquisition`
state discarded `Reset` on the last TR change, so no target was eligible. LE2
pink's `$10 → $30 → $20` works, as do the direct `$10 → $00` sequences used
by LE1 and the authored diagnostic. An authored synthetic cartridge isolates
these outcomes without game assets. These are software observations, not
hardware confidence upgrades.

A temporary experiment preserving `Reset` across TR changes restores optical
delivery without changing M3, pulse width, transport or any title offset. It
does not distinguish a global TL gate from per-gun reset history. Ben Ryves's
[April 2020 adapter report](https://benryves.com/journal/date/2020/4) describes
global TL gating and reports LE2 working on a stock Mega Drive (`single-source`
for that compatible adapter; original Justifier internals remain `unknown`).
Eke's reset/arm example in the existing I/O spec is from LE1 and does not settle
LE2's intervening selection.

**Research-time hypothesis, superseded by the level-gate contract below:**
selection changes during reset must not necessarily discard the preceding reset/enable condition. The minimal
decision is a separately reviewed selection/reset contract and implementation,
or original-gun measurements of the command sequences above. The existing
armed-TR-switch test alone is insufficient to settle reset-time TR changes.
No timing tuning or unregistered runtime hack is included in this research PR;
that research left the implementation unchanged. If a compatibility hypothesis is
shipped before the behavior is established, follow HACKS.md rather than silently
changing the accurate model.

## Justifier level gate (2026-12-07)

[light guns](../../crates/top-io/src/gun.rs) is the
implementation contract: TL and TR are levels, so Lethal Enforcers II blue
(`$10 → $30 → $00`) ends armed. That contract does not close this unknown.
Still unmeasured on a Konami gun: vectors V7 and V11, button readback while
TL is high, pulse width, transport, and the latch instant. A remembered-reset
machine that only preserves reset across a TR change is not the contract, even
though it also arms the three retail sequences.
