<!-- SPDX-License-Identifier: MPL-2.0 -->
# Game Boy / Game Boy Color compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts Game Boy and Game Boy Color cartridges without requiring any
boot ROM dump. No retail game has a recorded compatibility result yet.

## What starts

- **Library and File → Start.** Cartridges appear under two sidebar rows:
  **Game Boy** (`GB`) and **Game Boy Color** (`GBC`). Dual-mode cartridges
  (`$0143 == $80`) are listed under **Game Boy Color**. Super Game Boy
  enhanced cartridges (`$0146 == $03` and `$014B == $33`) carry the
  **SGB Enhanced** badge. Recognized extensions `.gb`, `.gbc`, `.cgb`, and
  `.sgb` invite inspection; the cartridge header, GBX footer, and built-in
  SHA-1 fact table determine the board and capabilities.
- **Automatic hardware model.** By default (`Hardware model = Auto`):
  - CGB-only and dual-mode cartridges run on **Game Boy Color (CGB-E)**.
  - Monochrome DMG-only cartridges run on **Game Boy (DMG-B)**, or on
    **Game Boy Color (CGB-E)** with DMG colourisation when global
    **Prefer Game Boy Color** is enabled.
  - Any game can override the hardware model individually (`DMG-B`, `MGB`,
    `CGB-E`, `AGB`, `DMG-0`, or `CGB-0`).
- **Presentation.** Monochrome DMG palette (`Auto`, `Classic DMG green`,
  `Pocket grey`, `Warm amber`, `Classic olive`, or `User palette`), integer
  CGB/AGB LCD colour correction, and integer fixed-point LCD frame blending
  apply live as final presentation downstream of canonical A/V digests.
- **Saves & RTC.** Battery-backed SRAM, MBC2 512-byte saves, MBC3/MBC30
  44/48-byte RTC saves, HuC3, TAMA5, and MBC6 durable images persist atomically
  in the Saves folder. Wall-clock offline RTC catch-up runs only at the host
  launch boundary and never inside `top-core`.
- **Input & rumble.** Dedicated 8-button Game Boy pad bindings (`Up`, `Down`,
  `Left`, `Right`, `B`, `A`, `Select`, `Start`) and MBC5 host gamepad rumble.
- **Developer power-on randomisation.** Under *Show advanced options*,
  **Power-on randomisation** draws a fresh host seed per cold boot for
  uninitialised RAM; deterministic default seeding remains the standard path.

## Boot ROM roles

No boot ROM dumps are required to play. In **Auto** mode, TopEmu uses an
official dump verified by exact byte length and SHA-1 when installed, otherwise
plays using the project's clean-room open boot ROM (`firmware/gb-boot`) or
deterministic handover. Choosing **Official boot ROM required** enforces an
exact verified official image and reports the missing or mismatched role before
touching any running game. Official dumps are required for Hardcore claims.

Monochrome roles use 256-byte images; colour roles use the conventional
2,304-byte layout including the unused `$0100–$01FF` hole (packed 2,048-byte
dumps are rejected). See `crates/top-content/src/firmware/gb.rs` and
`firmware/gb-boot/README.md`.

| Role | Console | Bytes | Official SHA-1 | Open boot ROM SHA-1 |
| --- | --- | --- | --- | --- |
| `gb-dmg` | Game Boy (`DMG-CPU A/B/C`, default DMG) | 256 | `4ed31ec6b0b175bb109c0eb5fd3d193da823339f` | `a2e1be3adea245c9164ddc60faf26fa3f8f8a97b` |
| `gb-mgb` | Game Boy Pocket (`CPU MGB`) | 256 | `4e68f9da03c310e84c523654b9026e51f26ce7f0` | `df981097b8dcbb3ded4aaedeefd99ddbbb1e5010` |
| `gb-dmg0` | Game Boy (`DMG-CPU 0`, early) | 256 | `8bd501e31921e9601788316dbd3ce9833a97bcbc` | — |
| `gb-cgb` | Game Boy Color (`CPU CGB A–E`, default CGB) | 2,304 | `1293d68bf9643bc4f36954c1e80e38f39864528d` | `89aab3e8fc7dced10685e5b7cc32972738d89a6d` |
| `gb-agb` | Game Boy Advance compatibility (`AGB`) | 2,304 | `fa5287e24b0fa533b3b5ef2b28a81245346c1a0f` | `27deaba0b17127731b36090e7233f708257bf322` |
| `gb-cgb0` | Game Boy Color (`CPU CGB 0`, early) | 2,304 | `df5a0d2d49de38fbd31cc2aab8e62c8550e655c0` | — |
| `gb-sgb` | Super Game Boy (`SGB`, SNES ICD2 host) | 256 | `aa2f50a77dfb4823da96ba99309085a3c6278515` | — |
| `gb-sgb2` | Super Game Boy 2 (`SGB2`, SNES ICD2 host) | 256 | `93407ea10d2f30ab96a314d8eca44fe160aea734` | — |

## Known limits

- Two-console Game Link cable, optical IR, and Game Boy Printer are tracked in
  [#818](https://github.com/Tower-of-Power/topemu/issues/818).
- Game Boy Pocket Camera sensor input is tracked in
  [#811](https://github.com/Tower-of-Power/topemu/issues/811).
- MBC7 accelerometer and EEPROM persistence are tracked in
  [#807](https://github.com/Tower-of-Power/topemu/issues/807).
- Super Game Boy SNES-side ICD2 host composition is tracked in
  [#953](https://github.com/Tower-of-Power/topemu/issues/953).
- SM83 / PPU / APU / Cart debugger views are tracked in
  [#819](https://github.com/Tower-of-Power/topemu/issues/819).
- Standalone GBS music playback is tracked in
  [#823](https://github.com/Tower-of-Power/topemu/issues/823).

## How to report

Emulator bugs (crashes, graphics/audio glitches, mapper/save problems, or boot
ROM validation issues) belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the hardware profile, build, boot ROM role/class, and cartridge by SHA-1.
Never attach ROM or boot ROM bytes.

Per-game results belong in
[Tower-of-Power/games](https://github.com/Tower-of-Power/games): one issue per
system, game, and region. Titles are `[GB] Game` or `[GBC] Game (Region)`.
Omit `(World)`. Labels are `sys:gb` and `sys:gbc`. Open a
[new game entry](https://github.com/Tower-of-Power/games/issues/new?template=new-game.yml)
or comment on the canonical issue with a
[test report](https://github.com/Tower-of-Power/games/issues/new?template=test-report.yml).
The library's report action fills the new-game form with `sys:gb` or `sys:gbc`.
List CRC32, MD5, SHA-1, and the file size in bytes for each dump, with no ROM,
boot ROM, or private paths.

Owner-verified results: none recorded yet.
