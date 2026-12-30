# TopEmu

<img src="assets/icon/topemu-256.png" alt="TopEmu app icon" width="128">

TopEmu stands for Tower of Power Emulator, named after the “Tower of Power”
nickname for a Mega Drive, Mega CD and 32X stacked together.

TopEmu is a pre-release emulator focused on hardware accuracy. Its rule is
model first, fast second: speed comes from shortcuts derived from the exact
model and checked against it, and a game never has to be named to run
correctly. [Why TopEmu exists](docs/VISION.md) explains the reasons.

The library covers these systems:

| Maker | Systems |
| --- | --- |
| Sega | Mega Drive / Genesis, Mega CD / Sega CD, 32X, 32X CD, Master System, Game Gear, SG-1000, SC-3000, Mega LD (Pioneer LaserActive with the Sega PAC), Dreamcast |
| Nintendo | NES / Famicom, Famicom Disk System, Super Nintendo / Super Famicom, Game Boy, Game Boy Color, Game Boy Advance, Virtual Boy, Nintendo 64 |
| NEC | PC Engine / TurboGrafx-16, SuperGrafx, CD-ROM² / TurboGrafx-CD, LD-ROM² (LaserActive), PC-FX |
| SNK | Neo Geo (AES and MVS), Neo Geo CD, Neo Geo Pocket, Neo Geo Pocket Color |
| Atari | 2600, 5200, 7800, XEGS (cartridges), Lynx, Jaguar, Jaguar CD |
| 3DO | 3DO Interactive Multiplayer |
| Coleco | ColecoVision |
| Fairchild | Channel F |
| Magnavox | Odyssey (1972) |
| Mattel | Intellivision, Intellivision II |
| Tiger | Game.com, Game.com Pocket Pro |

Being listed does not mean that every game runs. The
[compatibility pages](docs/compatibility/README.md) record what has been
tested, and most systems have no sweep yet. Jaguar, Jaguar CD, Game.com,
Intellivision, Virtual Boy, ColecoVision, Channel F and Nintendo 64 have yet to
be verified with real software.

The [Sega Saturn](docs/compatibility/saturn.md) starts from its BIOS with
an empty drive. Use **Game → Start console without a game**. Saturn disc
images cannot run yet.

## Build from source

Install Rust through rustup. The repository pins the toolchain. Install a
native compiler and build tools for the SDL and shader dependencies, then run:

```sh
cargo build --locked --release -p top-app
```

The desktop executable is `target/release/topemu` (`topemu.exe` on Windows). Game
images and console BIOS files are user-supplied. If a system requires a BIOS,
configure your own file in the app. 3DO requires a user-supplied system BIOS
for the selected console model. The project includes source for its open TMSS
replacement.

Atari Jaguar requires the Jerry waveform ROM. Cartridges start from a boot ROM
made by this project if you supply no console boot firmware, except in Hardcore
mode. Atari Jaguar CD requires the console boot firmware and the CD expansion
boot firmware. Supply the optional Memory Track cartridge firmware to enable
Memory Track saves.

## Downloads

Builds for Windows (x64 and Arm64), macOS (Apple silicon) and Linux (x64
and Arm64) are published on the
[releases page](https://github.com/Tower-of-Power/topemu/releases). Releases
without the pre-release mark are the stable builds. macOS builds are not
notarized: open the app the first time with right-click > Open.

## Libretro cores

TopEmu creates an empty `Documents/TopEmu/Libretro` folder. Place your own
trusted libraries there. **Settings → Libretro cores** shows the active path,
lets you add folders and rescans them on request. Existing `Cores` folders
under the data root are still scanned.

Use **Open with libretro core…** or run `topemu --core ID-OR-PATH [ROM]`.
The same selection works with `topemu --headless-libretro ID-OR-PATH [ROM] [--fields N]`.
For example, `genesis_plus_gx` selects `genesis_plus_gx_libretro`.
The [MCP server](docs/tools/mcp.md#hosted-libretro-cores) can run a hosted
core alongside a built-in system.

TopEmu hosts software-rendered cores. GPU hardware rendering (Tier H2) is
deferred. See the [libretro host spec](docs/specs/libretro-host.md) for
compatibility, discovery and save behaviour.

## Mega Drive region

A Mega Drive, 32X or Mega CD game starts on the console region it declares.
**Region**, in the Mega Drive settings, selects Japan, USA or Europe instead.
See [Mega Drive region](docs/mega-drive-region.md) for the rules.

## What the library lists

The library lists a file when it can tell which system it is for. A file whose
header, signature or known hash fits several systems is listed under one of
them, then under the one you start it on. A cartridge takes the first of its
systems in the sidebar's order, with Master System ahead of Game Gear. A disc
takes the first system that the dialog offers.

Other files are left out, such as chip dumps from an arcade set that only have
the size of a cartridge. To play one anyway, open it with **File → Open game…**
and choose its system. If its folder is in the library, it is then listed under
the system it ran on.

## Mega CD and 32X CD discs

TopEmu starts a Sega disc on a 32X CD when the disc asks for one, and on a
Mega CD otherwise. A disc announces itself as 32X CD with `SEGA 32X`, space
padded to 16 bytes, at offset `$100` of its first sector. TopEmu also knows
the retail 32X CD releases that leave this out. Homebrew often has no mark.
For those discs, select the game in the library and set **Disc system** under
**Details**. Your choice always wins over detection.

## Listen to a game soundtrack

Select a game in the library and open **Music** between **Details** and
**Hacks**. Choose a track or **Play track** to listen without starting the
game or loading a BIOS. The list preserves disc numbering and skips data
tracks. Playback advances through the list. **Repeat** loops the current
track. Leaving the tab or changing games stops playback.

The player reads individual CUE/BIN and CHD discs with CD audio, plus
supported MD+ packs with a saved or same-name CUE. It cannot yet extract
music from a ROM. Stop a running game and close the separate **Tools →
Music** editor before listening.

## Debug a Mega Drive game

Choose **Debug → Open debugger**. The [workspace guide](docs/debug-workspace.md)
covers memory search, edits, CPU profiling, hardware diagnostics and local GDB.
Agents can run and debug games without a window through the
[MCP server](docs/tools/mcp.md) (`topemu --mcp`). The [agent skills](skills/README.md)
teach a coding agent to use it.
For an Atari 2600 game, see the [Atari 2600 debugger guide](docs/debug-atari-2600.md).
For a Game Boy or Game Boy Color game, see the [Game Boy debugger guide](docs/debug-game-boy.md).
For an Atari 5200 game, see the [Atari 5200 debugger guide](docs/debug-atari-5200.md).

For an Atari XEGS game, see the [Atari XEGS debugger guide](docs/debug-atari-xegs.md).

For an Atari Lynx game, see the [Atari Lynx debugger guide](docs/debug-atari-lynx.md).
For an Atari 7800 game, see the [Atari 7800 debugger guide](docs/debug-atari-7800.md).

## Capture a game in OBS

Start a game and choose **View → Hide interface (for capture)**. In OBS, add **Game Capture**,
choose **Capture specific window**, and select TopEmu. Turn off cursor capture
in OBS if needed. The game keeps its aspect ratio and scaling settings.

This mode hides the interface in the TopEmu window as well as in the recording.
Moving the pointer to the top edge leaves the picture alone. Press **Esc** in
TopEmu to restore the controls and see pending messages. Closing the game
also restores the interface.

## RetroAchievements

TopEmu integrates the official MIT-licensed `rcheevos` `v12.5.0` library for
RetroAchievements support (see [ADR-0022](docs/adr/0022-retroachievements.md)).
Hardcore submissions remain gated off in public builds until RetroAchievements
RAdmin approval is complete. See the
[RetroAchievements approval compliance package](docs/retroachievements-approval.md)
for console maps, Hardcore Gate P citations, the upstream `rc_libretro.c`
disallowed-options draft, and the pre-submission test checklist.

## Reporting problems

Use [this repository's issue tracker](https://github.com/Tower-of-Power/topemu/issues)
for emulator bugs: crashes, wrong behaviour, UI problems and feature requests.
Include the system, your build version and reproduction steps. In
Settings > General, turn on "Save diagnostic logs" and attach the log. Identify
any required media by hash.

## Games, compatibility, cheats and hacks

Per-game information lives in the
[Tower-of-Power/games](https://github.com/Tower-of-Power/games) repository,
which the app reads:

- **Compatibility reports**: one issue per system, game and region. Open a
  [test report](https://github.com/Tower-of-Power/games/issues/new?template=test-report.yml)
  or a [new game entry](https://github.com/Tower-of-Power/games/issues/new?template=new-game.yml).
- **Cheats** and **media** (box art, title screen, screenshots): use
  [Media or cheats](https://github.com/Tower-of-Power/games/issues/new?template=resource.yml).
  Validate cartridge codes against the exact ROM hash. 3DO supports RAM codes
  tied to the disc's raw Redump data-track SHA-1.
- **ROM hacks, translations and recolors**: each gets its own entry with a
  hosted patch that the app applies at load. Use
  [Hack / translation / recolor](https://github.com/Tower-of-Power/games/issues/new?template=hack.yml).

Never attach ROMs, BIOS files or disc images to either repository.

## 32X homebrew on the Mega EverDrive PRO

Put the V27 cartridge and its matching `mega-pro.rbf` in the same folder.
TopEmu checks the `SEGA SSF` header and identifies the board from its RBF.
Rebuilding the game can change every program hash without changing the board.
Keep each kit in a separate folder because all SSF images there share the RBF.
A same-stem CUE supplies optional MD+ music for M92. The normal 32X BIOS
requirements apply.

For a new board 0 project, put a text file named `demo.32x.fpga` beside
`demo.32x` containing the single word `m92`. This works without an RBF.
Use `ssf` for the standard PRO mapper. This per-file selection takes priority
over folder settings. An SSF kit with an RBF can also declare its model in
`mega-pro.rbf.ares`. An explicit headless `--device m92` overrides both.
An unknown RBF requires a model declaration or an explicit standard PRO
selection. Selecting a mapper cannot supply a missing FPGA renderer.

Two additional graphics boards are experimental. Open the cartridge
from the desktop library with the kit folder structure intact.

- **ORFX kit 14** (`orfx`, OutRun v38) includes the ORDBG monitor and
  uses the same-stem CUE and BIN for optional MD+ music.
- **CartFX-HUR v4** (`cartfx-hur`, Hurrican B58) uses the Mega CD drive.
  The EDCD launcher looks for a same-stem CUE beside the cartridge or
  in the `CD` subfolder. Supply both 32X and regional Mega CD BIOS files.
  The standalone board test cartridge can run without a disc.

These model names also work in the per-image declaration above. Use Play
with Strict video off. Save states, rewind, exact debugging and deterministic
replay are unavailable for both accelerators. Timing and contention are
[unverified on hardware](docs/unknowns/U-0967-pro-renderer-timing.md).

For a standalone EDCD launcher with no FPGA files, the desktop app looks
for a same-stem CUE, then pairs `name_EDCD.32X` with `name_MegaEverDrivePro.cue`
for 32X CD Mode 1. A disc pairing saved in the library takes precedence.

The built-in Rust M92 core runs the arcade program and graphics from
the cartridge. The RBF identifies the board. No plug-in or separate
arcade ROM set is required. This experimental model targets board 0
(Leo) and uses estimated V33 instruction timing.

Open the cartridge in the desktop app or run it headless.

```sh
topemu --headless leo.32x --device m92 --fields 120
```

Use Play with Strict video off. Save states, rewind, exact debugging
and deterministic replay remain unavailable until the complete board
state can be serialized. Ordinary cartridge saves use the PRO battery file.
See the [board contract](docs/specs/m92-board.md) and
[V33 notes](docs/specs/m92-v33.md).

The focused tests exercise the bank window, frame encoder, and native
CPU and video paths with synthetic media. The guest fixture arms the
board and reads a frame, palette, and sound command. Verifying V27 gameplay
requires the matching kit and 32X BIOS.

```sh
cargo test -p top-m92
cargo test -p top-core -p top-runtime -p top-app --lib --bins m92
```

## License

TopEmu is licensed under the [Mozilla Public License 2.0](LICENSE).
See [NOTICE](NOTICE) for third-party licences and
[CONTRIBUTING.md](CONTRIBUTING.md) for contribution guidelines.
