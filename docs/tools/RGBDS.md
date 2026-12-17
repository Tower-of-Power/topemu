<!-- SPDX-License-Identifier: MPL-2.0 -->
# RGBDS build tool

[RGBDS](https://rgbds.gbdev.io/) is the assembler and linker suite for Game
Boy and Game Boy Color programs. TopEmu uses it only as a **build tool** for the
Game Boy test cartridges (`testroms/gb`) and the open boot firmware
(`firmware/gb-boot`). It is never linked into TopEmu, never shipped, and its
output is never committed. Those two directories do not exist yet. They arrive
with the M-GB milestone (#742).

## Pin

| Item | Value |
|---|---|
| Version | 1.0.4 (released 2026-09-22) |
| Tag | `v1.0.4`, commit `f7b8207322aa9e3714ef0d98d01989f320103026` |
| Source archive | `rgbds-source.tar.gz` from the GitHub release |
| Archive SHA-256 | `17a92be6ef6b3c15b90ef01808359d981c5399b19d7ba17aa36e676aa0911e04` |
| Licence | MIT (copyright Carsten Sørensen and RGBDS contributors) |
| Programs | `rgbasm`, `rgblink`, `rgbfix`, `rgbgfx` (each prints `<name> v1.0.4`) |

Every Game Boy build rule must call these programs from the pinned prefix, so a
different system RGBDS cannot change a fixture. A bump of the pin is its own
change: update `tools/build-rgbds.sh`, this table, and rebuild every fixture.

## Install

```sh
tools/build-rgbds.sh [prefix]
```

The script downloads the release archive, checks the SHA-256 above, builds with
CMake in a throwaway directory under `$TOP_SCRATCH` (default
`~/.cache/topemu-scratch`), installs, and removes the build tree. It needs
CMake, make, a C++ compiler, bison, flex, pkg-config, libpng development files, curl,
tar and coreutils (make is needed by CMake's default generator). `RGBDS_JOBS` sets the build parallelism (default 4). The default prefix is `$TOP_GB_RGBDS` or
`~/.local/opt/top-rgbds-1.0.4`. The script is idempotent: it exits at once if
the prefix already holds all four programs at the pinned version. The prefix
keeps the upstream `LICENSE` and a `PIN` file with the tag and commit under
`share/doc/rgbds/`.

Put `<prefix>/bin` on `PATH`, or point a build rule at it. On the bench host
the four programs are also linked into `~/.local/bin`.

## Qualification

The pinned build assembles SameBoy v1.0.5's seven open boot ROMs (DMG, MGB,
CGB0, CGB, AGB, SGB, SGB2) during `make tester`, which is the oracle build
documented in the private corpus README. No other qualification is claimed.

## NOTICE

`NOTICE` inventories what TopEmu distributes. RGBDS is a development tool that
is not distributed, so it has no entry, the same as Macroassembler AS
(`tools/build-ngp-asl.sh`) and GNU Binutils (`tools/build-x32-binutils.sh`).
If a later change makes a distribution include an RGBDS binary, or links any
RGBDS code, add the MIT notice to `NOTICE` in that change.
