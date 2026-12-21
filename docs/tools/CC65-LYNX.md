<!-- SPDX-License-Identifier: MPL-2.0 -->
# cc65 build tool for Atari Lynx and PC Engine

[cc65](https://cc65.github.io/) builds the Atari Lynx fixtures in
[`testroms/lynx`](../../testroms/lynx/README.md) and the PC Engine fixtures in
[`testroms/pce`](../../testroms/pce/README.md). The toolchain is a fixture
build dependency.

## Pin

| Item | Value |
| --- | --- |
| Version banner | `V2.18 - Git 5552824` for `cc65`, `ca65`, and `ld65` |
| Revision | [`555282497c3ecf8b313d87d5973093af19c35bd5`](https://github.com/cc65/cc65/tree/555282497c3ecf8b313d87d5973093af19c35bd5), the V2.19 release commit |
| Source | [GitHub source tarball at the pinned commit](https://codeload.github.com/cc65/cc65/tar.gz/555282497c3ecf8b313d87d5973093af19c35bd5) |
| Archive SHA-256 | `62c77f00ef4141153a0ddecef06ca086c11c68f14d022beadeaf353d1d833ff1` |
| Licence | [Zlib](https://github.com/cc65/cc65/blob/555282497c3ecf8b313d87d5973093af19c35bd5/LICENSE) |

## Install on Linux

```sh
tools/build-cc65.sh [prefix]
```

The helper needs Bash, GCC, GNU `ar` and `make`, curl, tar and GNU coreutils.
It fetches and verifies the archive before extraction, builds the three tools
and `ar65`, and builds the upstream `lynx` and `pce` target libraries. It sets the build
ID explicitly so the same source archive reports the pinned Git revision.
It removes the source and build tree under `${TMPDIR:-/tmp}` on exit.
cc65 records time and file metadata in its target archive. The linked
cartridge and BLL images are the byte-reproducible fixtures.

The default prefix is `$TOP_LYNX_CC65` or `~/.local/opt/top-cc65-5552824`.
`CC65_JOBS` controls build parallelism and defaults to 4. The prefix contains
the tools in `bin/`, the upstream target data under `share/cc65/`, and the
upstream licence and exact commit under `share/doc/cc65/`. Point
`TOP_LYNX_CC65` at a custom prefix for the Lynx fixture build. To use the built
tools directly, set `CC65_HOME` to `<prefix>/share/cc65` so headers,
configurations and libraries resolve from that install.

The install includes the upstream configuration and library for standard
`ld65 -t pce` links. For the assembly-only PCE fixtures, the gate uses
`ca65 -t pce --cpu huc6280` and passes the fixture's memory layout to
`ld65 -C`. The [PCE fixture recipe](../../testroms/pce/README.md) shows how
the gate provisions the same pin in scratch and selects it by prefix.

## Cartridge bootstrap

The cart uses Karri Kaksonen's pre-encrypted homebrew bootstrap distributed
in the pinned cc65 Lynx target under the upstream Zlib licence. Its source is
[`libsrc/lynx/bootldr.s`](https://github.com/cc65/cc65/blob/555282497c3ecf8b313d87d5973093af19c35bd5/libsrc/lynx/bootldr.s)
at that commit, with source-file SHA-256
`019d733215e9ecfeb7ea668df5dd67bda45012d74ec759a4b1eb3f0ca503e1e9`.
It is supplied by the checksum-verified tarball and assembled into `lynx.lib`.

The 203-byte linked loader region in `mailbox.lnx` (after the 64-byte LNX
container header and before the directory) has SHA-1
`849f757512725cef103b8def1ea24a52ee4876cf`. The stock boot ROM reads and
decrypts the pre-encrypted first stage at power-on. The resulting loader
loads the fixture payload from its directory entry into RAM and transfers
control to it. Only the bootstrap's first stage is encrypted. The BLL image
has a direct RAM load header and contains the mailbox program alone. See the
[cc65 Lynx target documentation](https://cc65.github.io/doc/lynx.html#s3).

The build installs cc65's licence alongside its toolchain. The repository and
TopEmu distributions contain no cc65 source, bootstrap bytes or generated
test images, so there is no corresponding redistribution entry in `NOTICE`.
