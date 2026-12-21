# Super Nintendo / Super Famicom compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

Super Nintendo / Super Famicom support is in development. See the
[M-SNES epic (#651)](https://github.com/Tower-of-Power/topemu/issues/651).

Compatibility results come from user reports only. None have been recorded yet.

## How to report

Search [Tower-of-Power/games](https://github.com/Tower-of-Power/games) by the full
canonical ROM SHA-1 and catalogue title. Comment on the existing game issue
when possible. For a new game, use `[SNES] Game (Region)` with `sys:snes`,
omit `(World)`, and list revisions in the issue body.

The SNES forms become available when the
[games repository update](https://github.com/Tower-of-Power/games/pull/10) lands.
Use the [compatibility report](https://github.com/Tower-of-Power/games/issues/new?template=snes-compatibility.yml)
for per-game results, the [cheat form](https://github.com/Tower-of-Power/games/issues/new?template=snes-cheats.yml)
for cheat codes, and the [hack or translation form](https://github.com/Tower-of-Power/games/issues/new?template=snes-hack.yml)
for modifications. Give each modification its own issue and link its base game.

Include the ROM's revision, CRC32, MD5, SHA-1 and byte size. Hash canonical
cartridge bytes with the copier header removed and any recognized interleave
normalized. Record the TopEmu version and full commit, OS, board profile,
region, IPL choice, enabled patches or cheats, steps, and the progress you saw.
For emulator bugs, use the [TopEmu tracker](https://github.com/Tower-of-Power/topemu/issues)
and link the game report. Share hashes, metadata and cheat strings only.

## Cheat codes

- **Game Genie** uses `XXXX-XXXX`. The eight characters use a substitution
  alphabet to encode a replacement byte and a permuted 24-bit CPU address.
- **Pro Action Replay** uses `BBAAAADD`, eight hex digits. `BB` is the bank,
  `AAAA` is the address within the bank, and `DD` is the replacement byte.

Include each code's effect and validation evidence for the exact canonical
ROM SHA-1.

## MSU-1 packs

Add the manifest or pack name and revision, the canonical base ROM SHA-1 or
SHA-256, and any required patch identity. Record the `<stem>.msu` size in bytes
and SHA-256, or mark the data file absent for an audio-only pack. Include the
audio track count, track numbers, and loop points as zero-based PCM sample
frames. Identify the affected `<stem>-<n>.pcm` track when reporting a problem.

## Translations and hacks

Declare the D8 patch input separately from the canonical game identity:

- `base_hash` is the lowercase SHA-1 or SHA-256 of the exact bytes the patch
  expects.
- `input_representation = "unheadered"` means linear ROM bytes without a copier
  header. `input_representation = "headered"` means a 512-byte copier header
  followed by the linear ROM bytes. Include the header in `base_hash` for
  headered input.

Keep the canonical ROM SHA-1 as the game key in either case. IPS offsets are
used as authored, with no automatic 512-byte adjustment. Report the patch
format, digest and public source as metadata.

These examples use synthetic placeholder hashes and provide no compatibility
evidence.

| Example | `base_hash` | `input_representation` | Format | Patch SHA-1 |
| --- | --- | --- | --- | --- |
| Translation | `0000000000000000000000000000000000000000` | `"unheadered"` | BPS | `1111111111111111111111111111111111111111` |
| Enhanced Colors | `2222222222222222222222222222222222222222222222222222222222222222` | `"headered"` | IPS | `3333333333333333333333333333333333333333` |
| Speed Hack | `4444444444444444444444444444444444444444` | `"unheadered"` | IPS | `5555555555555555555555555555555555555555` |
