<!-- SPDX-License-Identifier: MPL-2.0 -->
# Game Boy Advance compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

**No game has been tested.** No sweep, game run or owner check has been
recorded, so nothing on this page says that any title works. Results will come
from user reports. The sections below describe what the source code implements
([M-GBA](https://github.com/Tower-of-Power/topemu/issues/458),
[ADR-0034](../adr/0034-gba-family.md)). The epic's code was merged without
running its tests; one general test pass is still pending.

## Supported hardware

- Game Boy Advance cartridges: ARM7TDMI, DMA, timers, interrupts, Game Pak
  prefetch, the video modes, the PSG and Direct Sound channels, and the Game
  Pak bus.
- **Screen model** setting: AGB, SP (AGS-001 or AGS-101), Micro or Game Boy
  Player. All of them currently show the same unfiltered colours. Frame
  blending is optional. Both apply live.
- **Library.** `.gba` and `.agb` files, loose or archived. 64 MiB GBA Video
  paks must be loose files (archive members are capped at 33 MiB) and are
  recognised by catalogued hash only.

## Boot modes

No BIOS dump is required.

- **BIOS.** `Auto` uses the stock BIOS from Settings → BIOS when installed, and
  the project's open BIOS ([`firmware/gba-openbios`](../../firmware/gba-openbios))
  otherwise. A chosen file that is not the approved dump is an error, not a
  silent fallback. `Stock BIOS` refuses to start without the approved dump.
  `Open BIOS` always uses the project image.
- **Boot path.** `Intro` runs the BIOS startup. `Direct` starts at the
  cartridge entry point, and still uses a BIOS image for exceptions and SWIs.
- BIOS and boot path apply on the next start.

The only approved stock dump is 16,384 bytes with SHA-1
`300c20df6731a33952ded8c436f7f186d25d3492`. Never attach it to a report.

## Save types

SRAM 32 KiB, Flash 64 KiB, Flash 128 KiB, EEPROM 512 B and EEPROM 8 KiB.
The type comes from, in this order: your **Save type** setting, the built-in
hash catalogue, the SDK library strings in the ROM (a heuristic), or none.
An EEPROM whose size cannot be resolved is not written; choose the size in
settings. Changing the save type needs a restart.

Battery and cartridge clock files are kept in the Saves folder. There are ten
save state slots, and rewind. After you load a state or rewind, the battery
file is no longer updated for that session.

## Peripherals

| Peripheral | Status in the desktop app |
| --- | --- |
| Buttons, including L and R | Bindable keyboard and controller inputs |
| Real-time clock | Set **Cartridge clock** to `Present`: `Auto` relies on a catalogue that lists no clock cartridges yet ([#1859](https://github.com/Tower-of-Power/topemu/issues/1859)). Start time is host time or a fixed date |
| Solar, gyro and tilt sensors, rumble | Not available ([#515](https://github.com/Tower-of-Power/topemu/issues/515)) |
| e-Reader | The three catalogued cartridge revisions are emulated; the app cannot swipe a card yet ([#1859](https://github.com/Tower-of-Power/topemu/issues/1859)) |
| Link cable, 2–4 consoles | Core, session and rollback netplay code only; no way to start it in the app ([#518](https://github.com/Tower-of-Power/topemu/issues/518), [#1859](https://github.com/Tower-of-Power/topemu/issues/1859)) |
| Wireless Adapter | Two local consoles via `GbaLinkTopology::Wireless` in the core and session APIs. No desktop selector or wireless multiboot ([#641](https://github.com/Tower-of-Power/topemu/issues/641)) |
| UART, JOY Bus, Game Boy Player link | Not implemented ([#644](https://github.com/Tower-of-Power/topemu/issues/644), [#648](https://github.com/Tower-of-Power/topemu/issues/648)) |

## Known limits

- Game Boy and Game Boy Color cartridges are not run on a GBA
  ([#602](https://github.com/Tower-of-Power/topemu/issues/602)). They start on
  the [Game Boy family](game-boy.md).
- Multiboot images (`.mb`) are not supported
  ([#524](https://github.com/Tower-of-Power/topemu/issues/524)).
- No GBA cheat screen (the core supports raw, GameShark / Action Replay and
  CodeBreaker codes) and no RetroAchievements
  ([#1859](https://github.com/Tower-of-Power/topemu/issues/1859)).
- Hardcore, Ranked and Verify admission rules exist in the session layer, but
  no app screen submits a claim.
- Performance has not been measured
  ([#512](https://github.com/Tower-of-Power/topemu/issues/512)).
- Emulator debug-log ports, homebrew fault diagnostics, GSF playback, the
  Play-Yan cartridge and a libretro core are not implemented
  ([#621](https://github.com/Tower-of-Power/topemu/issues/621),
  [#625](https://github.com/Tower-of-Power/topemu/issues/625),
  [#629](https://github.com/Tower-of-Power/topemu/issues/629),
  [#653](https://github.com/Tower-of-Power/topemu/issues/653),
  [#657](https://github.com/Tower-of-Power/topemu/issues/657)).
- Hardware behaviour that is still unknown is listed in the module headers
  of `crates/top-gba/`, `crates/top-cart/src/gba/` and
  `crates/top-core/src/gba/` (sparse ids in the U-2600 to U-2679 block).

The debugger has ARM panels, hardware viewers and a GDB target. The reference
emulator setup used during development is described in
[gba-oracle.md](gba-oracle.md).

## How to report

Per-game results belong in
[Tower-of-Power/games](https://github.com/Tower-of-Power/games), with one issue
per system, game and region. Titles are `[GBA] Game (Region)`, without
`(World)`; the label is `sys:gba`. Translations and hacks have their own
issues. Open a
[new game entry](https://github.com/Tower-of-Power/games/issues/new?template=new-game.yml)
or comment on the existing issue with a
[test report](https://github.com/Tower-of-Power/games/issues/new?template=test-report.yml).
File emulator bugs in the
[TopEmu tracker](https://github.com/Tower-of-Power/topemu/issues) and link the
game report. Give CRC32, MD5, SHA-1 and byte size for each dump, the TopEmu
version and commit, the OS and the boot firmware used. Never attach ROM,
BIOS or save bytes.

Owner-verified results: none recorded yet.
