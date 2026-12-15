# TopEmu

<img src="assets/icon/topemu-256.png" alt="TopEmu app icon" width="128">

TopEmu stands for Tower of Power Emulator, named after the “Tower of Power”
nickname for a Mega Drive, Mega CD and 32X stacked together.
TopEmu is a pre-release emulator focused on hardware accuracy. It covers the Sega Mega Drive / Genesis, Mega CD / Sega CD, 32X and 32X
CD, Master System, Game Gear, SG-1000, SC-3000, and Neo Geo CD. Support for
Pioneer LaserActive with the Sega PAC (Mega LD) is in development.

## Build from source

Install Rust through rustup. The repository pins the toolchain. Install a
native compiler and build tools for the SDL and shader dependencies, then run:

```sh
cargo build --locked --release -p top-app
```

The desktop executable is `target/release/topemu` (`topemu.exe` on Windows). Game
images and console BIOS files are user-supplied. If a system requires a BIOS,
configure your own file in the app. The project includes source for its open
TMSS replacement.

## Downloads

Builds for Windows (x64 and Arm64), macOS (Apple silicon) and Linux (x64
and Arm64) are published on the
[releases page](https://github.com/Tower-of-Power/topemu/releases). Releases
without the pre-release mark are the stable builds. macOS builds are not
notarized: open the app the first time with right-click > Open.

## Capture a game in OBS

Start a game and choose **View → Game only (OBS)**. In OBS, add **Game Capture**,
choose **Capture specific window**, and select TopEmu. Turn off cursor capture
in OBS if needed. The game keeps its aspect ratio and scaling settings.

This mode hides the interface in the TopEmu window as well as in the recording.
Moving the pointer to the top edge leaves the picture alone. Press **Esc** in
TopEmu to restore the controls and see pending messages. Closing the game
also restores the interface.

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
- **Cheats** (Game Genie, Pro Action Replay and RAM codes validated against
  the exact ROM hash) and **media** (box art, title screen, screenshots): use
  [Media or cheats](https://github.com/Tower-of-Power/games/issues/new?template=resource.yml).
- **ROM hacks, translations and recolors**: each gets its own entry with a
  hosted patch that the app applies at load. Use
  [Hack / translation / recolor](https://github.com/Tower-of-Power/games/issues/new?template=hack.yml).

Never attach ROMs, BIOS files or disc images to either repository.

## R-Type Leo V27 on 32X

Put the V27 cartridge and its matching `mega-pro.rbf` in the same folder.
TopEmu identifies both files by SHA-1 and mounts the Mega EverDrive PRO
board. A same-stem CUE supplies optional MD+ music. The normal 32X BIOS
requirements apply.

Set `TOP_M92_HOST` to the absolute path of a trusted native library that
implements the m92host ABI and matches the OS and CPU architecture of
your TopEmu build. The library runs in the TopEmu process and starts
the live arcade board when the cartridge requests it.

Open the cartridge in the desktop app or run it headless.

```sh
TOP_M92_HOST=/absolute/path/to/m92host.so topemu --headless leo.32x --device m92 --fields 120
```

Live M92 runs in Play with Strict video off. The host has no state export,
so save states, rewind, exact debugging and deterministic replay are unavailable.
The desktop stores ordinary cartridge saves in the game's PRO battery file.

The focused tests exercise the bank window, frame encoder, and native
loader refusal paths with synthetic media. The guest fixture arms the
board and reads a frame, palette, and sound command. Verifying V27 gameplay
requires the matching kit, 32X BIOS and an independently supplied m92host.

```sh
cargo test -p top-core -p top-runtime -p top-app --lib --bins m92
```

## License

TopEmu is licensed under the [Mozilla Public License 2.0](LICENSE).
See [NOTICE](NOTICE) for third-party licences and
[CONTRIBUTING.md](CONTRIBUTING.md) for contribution guidelines.
