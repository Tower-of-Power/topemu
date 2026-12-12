# Tower of Power

Tower of Power is a pre-release emulator focused on hardware accuracy. The
project covers the Sega Mega Drive / Genesis, Mega CD / Sega CD, 32X and 32X
CD, Master System, Game Gear, SG-1000, SC-3000, and Neo Geo CD. Support for
Pioneer LaserActive with the Sega PAC (Mega LD) is in development.

## Build from source

Install Rust through rustup. The repository pins the toolchain. Install a
native compiler and build tools for the SDL and shader dependencies, then run:

```sh
cargo build --locked --release -p top-app
```

The desktop executable is `target/release/top` (`top.exe` on Windows). Game
images and console BIOS files are user-supplied. If a system requires a BIOS,
configure your own file in the app. The project includes source for its open
TMSS replacement.

Use [this repository's issue tracker](https://github.com/Tower-of-Power/topemu/issues)
to report problems. Include the system, your build version and reproduction
steps. Identify any required media by hash.

Tower of Power is licensed under the [Mozilla Public License 2.0](LICENSE).
See [NOTICE](NOTICE) for third-party licences and CONTRIBUTING.md
for contribution guidelines.
