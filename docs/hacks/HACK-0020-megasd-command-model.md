<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0020 — MegaSD MD+ interim command/reset model

- Status: replaced-by-model. See the MegaSD specification
  (`crates/top-cart/src/megasd.rs`, behaviour notes 3, 4, 7 and 8).
- Component: `top-cart`, formerly `HackId::MegaSdCommandModel`.
- Affects: explicitly selected MegaSD MD+ cartridge profile, no title matching.
- Former symptom with the switch disabled: construction refused the profile.
- Former interim model: every command took 384 MD master cycles. Reset, error,
  parameter order, fade, volume, loop and mix policies were our own choices.
- Replacement: the vendor manual where it speaks, otherwise the behaviour of
  Genesis Plus GX compared with PicoDrive. The specification gives the
  confidence level of each point. No hardware was measured.

| Point | Interim model | Contract |
|---|---|---|
| Command completion | 384 master cycles, busy visible | next reference tick, always reads ready |
| Key port read while open | undriven | `$CD54` |
| Byte write to the key port | closes the overlay | no effect |
| `$20`/`$21` response | previous value | 0 |
| `$13` while not playing | stored a fade | no effect |
| `$14` during a fade | cancelled the fade | no effect |
| `$15` during a fade | cancelled the fade | rescales it; the fade continues |
| Loop sector outside the track | command refused | loops from the track start |
| `$1B` limits | refused outside the disc or when end ≤ start | end clamped, or end of the start track |
| `$1B` and CUE loop comments | not applied | applied |
| `$1B` parameter above 1 | refused | bit 0 selects looping |

Reset values, big-endian parameters, linear volume and fades, gapless loops and
the 80% mix level did not change; they now have citations.

- The command model leaves the device clock independent of audio output.
  [The shared CD resampler](../../crates/top-audio/src/cd_resampler.rs)
  reconstructs the post-volume pairs at 48 kHz before the 80% mix gain
  (#261). MACH v10 saves the filter and the last admitted frame.
- The command model kept its CART layout and identity. A pending command from an
  older state completes at its saved tick. The saved `hack_active` flag and the
  identity byte of the former switch are frozen and carry no meaning.
- Evidence still wanted: run `testroms/megasd` and the probes in the unknowns on
  a named MegaSD with firmware 1.03 and 1.04.
- Unknowns: [U-0531](../unknowns/U-0531-mdplus-identification-reset-errors.md),
  [U-0532](../unknowns/U-0532-mdplus-audio-timing-mix.md).
- Issue: #260
