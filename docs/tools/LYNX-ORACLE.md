<!-- SPDX-License-Identifier: MPL-2.0 -->
# Atari Lynx headless oracle (Gearlynx)

TopEmu uses [Gearlynx](https://github.com/drhelius/Gearlynx) as the
**research-side headless automation oracle** for Atari Lynx I and Atari Lynx II
(epic #370, qualification #375). Gearlynx produces reference digests, register
snapshots, audio buffers, and hardware traces for Stage 1 research and corpus
manifests. Nothing from Gearlynx is linked into TopEmu, redistributed, or
copied into this repository.

## Clean-room boundary

- **Research-side only (Stage 1).** Only Stage 1 research tasks and offline
  corpus-generation scripts build or execute the oracle.
- **Stage 2 isolation.** Implementation agents writing `top-6502`, `top-mikey`,
  `top-suzy`, `top-cart`, or `top-core` **never** inspect Gearlynx (or Felix,
  Holani, Mednafen, or MAME) source code and **never** run the oracle during
  implementation. They work strictly from the `//!` hardware specification
  headers, committed tests, and pre-recorded digests.
- **No media in the repository.** The stock 512-byte Atari Lynx boot ROM and
  commercial or third-party ROMs stay in the external corpus under
  `$TOP_CORPUS_DIR` and are identified by hash only.

## Pin

| Item | Value |
|---|---|
| Upstream repository | <https://github.com/drhelius/Gearlynx> |
| Pinned commit | `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` (`Build: 29d44b8`) |
| Licence | GPL-3.0-or-later (informational only; nothing is linked or shipped) |
| Primary headless binary | `platforms/linux/gearlynx` (C++11 + SDL3, headless mode uses `SDL_Init(0)` with no window or audio device) |
| Zero-GUI library target | `platforms/libretro/gearlynx_libretro.so` (C++11, no SDL or OpenGL dependency) |
| Required stock boot ROM | Atari Lynx 512-byte boot ROM (`lynxboot.img`), SHA-1 `e4ed47fae31693e016b081c6bda48da5b70d7ccb` (CRC32 `0D973C9D`) or byte-`$1F9` alternate dump `de60f2263851bbe10e5801ef8f6c357a4bc077e6` (normalized to CRC32 `0D973C9D` on load; both dumps differ only at unreadable `MAPCTL` byte `$FFF9`) |
| Companion test suite (reference) | <https://github.com/drhelius/lynx-tests>, pinned commit `a920f01164d37edff94939993fbc0551e5b7000b` (MIT; same author as Gearlynx — see corroboration rule in [CLEAN-ROOM.md](../process/CLEAN-ROOM.md)) |

Bumping the pinned commit requires a dedicated review change updating this
table, [CLEAN-ROOM.md](../process/CLEAN-ROOM.md), and any regenerated oracle
digests.

## Build on Linux (outside the repository tree)

Build in a scratch or cache directory outside the TopEmu checkout (for example
`$HOME/.cache/top-lynx-oracle-29d44b8`):

### 1. Headless desktop binary (`gearlynx --headless`)

Prerequisites on Linux: GNU `make`, `g++` (or `clang++`), `pkg-config`,
OpenGL headers (`libgl`), and SDL3 development headers (`sdl3`, verified with
SDL3 3.4.22 on Arch Linux).

```sh
set -e
ORACLE_DIR="${TOP_CORPUS_DIR:-$HOME/.cache/top-lynx-oracle}/oracles/lynx/gearlynx-29d44b8"
mkdir -p "$ORACLE_DIR"
git clone https://github.com/drhelius/Gearlynx.git "$ORACLE_DIR/src"
git -C "$ORACLE_DIR/src" checkout --detach 29d44b8045c45575d1b587188a3d3d2b8dc56ea9
make -C "$ORACLE_DIR/src/platforms/linux" -j"$(nproc)"
cp "$ORACLE_DIR/src/platforms/linux/gearlynx" "$ORACLE_DIR/gearlynx"
"$ORACLE_DIR/gearlynx" --version
```

Expected version line: `Build: 29d44b8`.

### 2. Zero-GUI libretro shared library (no SDL3 or OpenGL required)

When building on a minimal headless Linux host without SDL3 or OpenGL headers,
the libretro target compiles the identical emulation core with only `g++`,
`gcc`, and `make`:

```sh
make -C "$ORACLE_DIR/src/platforms/libretro" -j"$(nproc)"
```

This produces `platforms/libretro/gearlynx_libretro.so`.

### 3. Upstream C++ ComLynx and UART self-tests (optional sanity check)

```sh
make -C "$ORACLE_DIR/src/tests" -j"$(nproc)" CFLAGS="-std=gnu99" comlynx comlynx-wire uart-turbo
"$ORACLE_DIR/src/tests/gearlynx-comlynx-wire-tests"
"$ORACLE_DIR/src/tests/gearlynx-comlynx-tests"
"$ORACLE_DIR/src/tests/gearlynx-uart-turbo-tests"
```

Note: `CFLAGS="-std=gnu99"` overrides the test Makefile's `-std=c99` so `miniz`
exposes POSIX `fseeko`/`ftello` cleanly on GCC 15+.

## Reproducible headless run recipe

Always run the headless binary in an isolated working directory with
`--portable` so it reads a controlled `config.ini` beside the binary and never
touches user configuration.

### Required stock `config.ini`

Place `config.ini` in the same directory as the `gearlynx` binary (with
`BiosPath` pointing to the owner-supplied 512-byte stock boot ROM in
`$TOP_CORPUS_DIR`):

```ini
[Emulator]
LegacySpriteRendering = false
ConsoleType = 2
RunAhead = 0
SoftPatching = false
StartPaused = true
BiosPath = /path/to/lynxboot.img
```

Set `ConsoleType = 1` for Atari Lynx I runs or `ConsoleType = 2` for Atari
Lynx II runs. Never leave `ConsoleType = 0` (`Auto`) when recording a
model-specific oracle digest, and never enable `LegacySpriteRendering = true`
(which swaps the incremental Suzy FSM for a coarse bulk renderer).

### Headless invocation flags

- **MCP JSON-RPC over stdio (single-console scripted inspection and capture):**

  ```sh
  env -u DISPLAY -u WAYLAND_DISPLAY \
    "$ORACLE_DIR/gearlynx" --headless --portable --mcp-stdio
  ```

  Exposes 85 JSON-RPC tools including BIOS/ROM loading (`load_bios`,
  `load_media`), single-step and frame stepping (`debug_step_into`,
  `debug_step_frame`, `debug_reset`), memory/register inspection
  (`read_memory`, `get_6502_status`, `get_mikey_registers`,
  `get_mikey_timers`, `get_mikey_audio`, `get_suzy_registers`), trace logging,
  framebuffer capture (`get_frame_buffer`, `get_screenshot`), and mixed stereo
  audio capture (`get_audio_samples`).

- **MCP over loopback HTTP (isolated port per instance):**

  ```sh
  env -u DISPLAY -u WAYLAND_DISPLAY \
    "$ORACLE_DIR/gearlynx" --headless --portable --mcp-http \
    --mcp-http-address 127.0.0.1 --mcp-http-port 7778
  ```

- **Debug-monitor TCP protocol (DAP-style JSON + raw RGBA framebuffer stream on `port + 1`):**

  ```sh
  env -u DISPLAY -u WAYLAND_DISPLAY \
    "$ORACLE_DIR/gearlynx" --headless --portable \
    --debug-monitor --debug-monitor-port 6502 "$ROM_PATH"
  ```

- **Multi-console local ComLynx (2 to 8 instances, shared memory session `1..255`):**

  Run each peer from its own `--portable` directory with `--headless` and the
  same `--comlynx-join N` session number (combined with `--mcp-http` on
  distinct ports or `--debug-monitor-port` on distinct ports).

## Determinism caveat and fixed-seed option

At pinned commit `29d44b8045c45575d1b587188a3d3d2b8dc56ea9`, Gearlynx's core
initialization seeds its internal PRNG from the host wall clock (`time(NULL)`),
which determines power-on CPU register values, uninitialized RAM contents, and
the initial Mikey shared timer prescaler phase (1..7). The standalone desktop
`--headless` CLI does not currently expose a command-line seed override.

- For tests and ROMs that initialize RAM, CPU registers, and timers before
  sampling (or measure relative intervals), the `--headless --mcp-stdio` binary
  is reproducible when driven with identical inputs and stock `config.ini`.
- For **bit-exact power-on or timer-phase oracle captures**, a research-side
  C++ harness linked directly against Gearlynx's `src/` core files (same source
  set as `tests/Makefile.sources`, zero SDL/OpenGL dependencies) must invoke
  the core's random-seed setter with a fixed 32-bit constant before resetting
  the machine, and record that constant in the trace provenance header.

## Verification status (2026-12-20, #375)

Distinguishing live verification from static inspection:

- **Verified live on Linux (x86_64, GCC + SDL3 3.4.22):**
  - Clean build of `platforms/linux/gearlynx` at commit
    `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` (`Build: 29d44b8`).
  - Clean build of zero-GUI `platforms/libretro/gearlynx_libretro.so`.
  - Displayless startup (`env -u DISPLAY -u WAYLAND_DISPLAY`) of
    `gearlynx --headless --portable --mcp-stdio`: completed JSON-RPC
    `initialize` and `tools/list` (85 tools) with clean exit and empty stderr.
  - Upstream C++ self-tests `gearlynx-comlynx-wire-tests`,
    `gearlynx-comlynx-tests` (multi-peer shared-memory IPC), and
    `gearlynx-uart-turbo-tests` all built and passed.
- **Verified statically (not run live):**
  - Stock-boot-ROM live execution of `drhelius/lynx-tests` ROMs and commercial
    cartridges was **not** run because the stock Atari Lynx boot ROM is not
    present locally (`TOP_CORPUS_DIR` unset). Live stock-boot-ROM oracle runs
    are pending an owner-supplied boot ROM in the external corpus.
  - All subsystem comparisons across Gearlynx, Felix, Holani, Mednafen `lynx`,
    and MAME `lynx` were verified directly against pinned upstream source
    trees, Gearlynx's published DSLogic captures, and `lynx-tests` hardware
    guides.
