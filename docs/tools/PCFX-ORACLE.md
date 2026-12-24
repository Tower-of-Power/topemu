<!-- SPDX-License-Identifier: MPL-2.0 -->
# PC-FX headless oracle (PCFXemu)

PCFXemu covers the project-authored PC-FX boot fixtures with its stock headless
runner and an out-of-process GDB probe. The runner captures RAM, video and
audio. The probe adds the V810 register and bus trace from reset to the fixture
completion PC. This setup needs neither an emulator source patch nor a
Mednafen fork for ORACLE0 (#637).

## Clean-room boundary

Anyone may inspect PCFXemu source, build the oracle or take captures, and
nothing is copied from it ([clean-room policy](../process/CLEAN-ROOM.md)). The
Python probe is TopEmu-authored instrumentation. It reads debug
symbols and emulator state in a separate process. Implementations use the
[fixture contract](../../testroms/pcfx/README.md), approved hardware specs and
recorded observations. The author of this tooling read the pinned PCFXemu
runner, core setup and trace sites, plus the Mednafen CPU mode declaration.
This qualification is based on source inspection. See the
[clean-room policy](../process/CLEAN-ROOM.md).

The recorded evidence is **differential agreement**. Mednafen 1.32.1
`pcfx.cpu_emulation=accurate` remains the reference contract for resolving
behavior differences. PCFXemu shares its V810 lineage and includes its own
timing changes. Agreement between the two counts as one emulator lineage.
Keep generated boot images, raw captures and emulator binaries in disposable
scratch. The tracked manifest contains only digests, counts, dimensions,
provenance and the original fixture's three result words.

## Pin and capability assessment

| Item | Value |
|---|---|
| PCFXemu source | [gameblabla/pcfxemu at `46e09734a9204c0bee09736bc54c68ba358abf55`](https://github.com/gameblabla/pcfxemu/tree/46e09734a9204c0bee09736bc54c68ba358abf55) |
| Target | `Makefile.headless`, Linux x86-64, GNU C11, little-endian, RGBA8888, zlib and libm |
| Profile | `pcfxemu-accurate-v1`, `FAST_VIDEO=NO`, `CHD=NO`, `PROFILE=0`, `CD_XFER_DEBUG=0`, `-O0 -g3 -fno-common -fno-inline -fno-optimize-sibling-calls` for GDB |
| CPU | Headless target compiles `PCFX_V810_ACCURATE_ONLY=1`. There is no runtime CPU switch in this build. |
| Runtime | Python 3.10+ and GDB with Python and inferior return-value support. Record GCC, GNU make, GDB and zlib versions with the final qualification. The producer records SHA-256 of the resulting binary and input ROM. |

| Requirement | Capability at the pin, by inspection |
|---|---|
| Boot #634 fixtures | With no positional media, `--bios-dir ./pcfx.rom --pcfx` boots the explicit 1 MiB image at `0xfff00000`. The loader accepts an unclassified BIOS of this size. The probe verifies the mapped bytes and reset PC. `--pcfxboot` is a different loader for code placed in RAM at `0x8000`. |
| Registers and completion | GDB observes the accurate dispatch loop after first-halfword fetch. It captures PC, the first halfword and both 32-entry register arrays. The final row is at `fixture_done`, after the final mailbox store. |
| RAM and I/O | Stock `--dump ram FILE` exposes the 2 MiB main RAM after the last requested field. Stock `--ram-csv FILE --ram-word OFFSET` samples selected little-endian words after each field. GDB logs the actual CPU data bus handler arguments and read results, so reads with side effects occur once. |
| Video | `--frame-csv FILE` reports dimensions and the FNV-1a digest of each rendered field's presentation buffer. `--screenshot FILE.png` saves the final visible RGBA crop for inspection. Y4M converts RGB565 to YUV and is outside this digest profile. |
| Audio | `--wav FILE` records 44.1 kHz interleaved stereo signed 16-bit PCM. The producer hashes the PCM payload and checks its length against the runner's count. |
| Cold start | PC-FX power-on clears main RAM and initializes CPU and devices. Use a fresh process, empty home and save root, no savestate, no disc or card, no 3D hardware, zero pad and no host settings. The probe checks zero initial main RAM. Qualify reproducibility with two independent cold launches per fixture. |

The upstream FE lab and KING IRQ tests use headless controller scripts and
RAM observations. The SoundBox capture harness exercises its subsystem
directly. Those tests are useful interface examples. The TopEmu mailbox
checks below cover this harness's own boot and trace boundary. The original
mailbox fixture exercises RAM writes. The consumer test also exports a control
that prepends a halfword write and read at port `0x0c80` and a main-RAM
word read before executing the same mailbox program.

## Trace and digest format

The probe stops observing at the first pre-dispatch sample at the fixture's
completion PC. The mailbox ends at `0xfff00030` and the I/O control ends at
`0xfff00040`. It fails after 256 dispatches or if the first
field ends before completion. It then removes its breakpoints and lets the
stock runner finish the requested fields. Thus the trace window ends at the
mailbox store, and the RAM, video and audio samples use whole-field
boundaries. Version 1 covers these first-field fixtures. Extending it across
fields requires an explicit clock rebase rule.

`trace.jsonl` starts with the ASCII line `pcfx-trace-v1`. Each subsequent
line is one JSON object. Keys are sorted, integers are unsigned decimal
values and lines end with LF. Object order is capture order.

- `kind="cpu"` includes `cycle`, `pc`, `op`, `gpr` and `sys`. The
  timestamp is the first-field V810 cycle counter after fetching the first
  halfword and before dispatch. `op` is that halfword. The two arrays use
  architectural register indices, with `sys` carrying the backing slots,
  including reserved slots. The completion row describes state on entry
  to the terminal self-branch.
- `kind="bus"` includes `cycle`, `space` (`mem` or `io`),
  `direction` (`r` or `w`), `width` in bytes, `address` and `value`.
  The cycle is sampled at handler entry, and the value is the write
  argument or the completed read result. These are CPU data bus beats,
  with the width chosen by the core. The probe omits instruction fetches,
  autonomous device accesses and nested handlers for mirrored I/O.
  An I/O port accessed through the memory bus appears as a memory access.

`run.json` records fixture, build and profile identities and the
observations. The observation hashes cover the complete versioned trace,
all 2 MiB of post-run RAM, and the PCM bytes with no WAV header. `video`
is in zero-based field order. Each digest is 64-bit FNV-1a with offset basis
`14695981039346656037` and multiplier `1099511628211` over the frontend's
reported 1024 × 480 presentation canvas, including areas outside the active
picture. The diagnostic reads width × 4 bytes per row in the pinned
little-endian RGBA8888 layout and advances by the frontend pitch.
Compare the dimensions and digest together.
`tools/pcfx_oracle.py compare` checks the same profile, boot SHA and
scenario before comparing the observations and locating the first
different trace line. Another producer must use the same sampling points
and serialization to be comparable.

The [offline consumer](../../crates/top-content/tests/pcfx_oracle.rs) checks
the manifest schema, evidence, reference pin, generated-image hashes,
mailbox words and digest entries. This cut has no executable TopEmu PC-FX
board to produce a matching trace or A/V capture. Board consumers can attach
the same boot fixtures and use this profile when they implement those
capture boundaries. With `TOP_PCFX_ORACLE_DIR` set, the test also verifies
the raw trace and RAM captured in the first run directory for each fixture.

## Ordered final pass

The build, captures, emulator tests and golden digests remain **to produce
in the final pass**. Run the following in order on a Linux x86-64 host with
GCC, GNU make, Git, pkg-config, zlib headers, GDB and Python. Use a disposable absolute
`SCRATCH` directory outside the checkouts and the pinned `V810_GCC`
binutils prefix from [V810-GCC.md](V810-GCC.md). Use one shell for the steps.

1. Prepare the scratch directory and both fixture builds. Set `SCRATCH` and
   `V810_GCC` before running these commands from the TopEmu root.

   ```sh
   set -eu
   mkdir -p "$SCRATCH/gnu" "$SCRATCH/rust"
   export CARGO_TARGET_DIR="$SCRATCH/cargo-target"
   testroms/pcfx/build.sh "$SCRATCH/gnu"
   TOP_PCFX_FIXTURE_DIR="$SCRATCH/rust" cargo test -p top-content --test pcfx_oracle \
     export_pcfx_oracle_fixtures -- --ignored --exact
   cmp "$SCRATCH/gnu/mailbox.bin" "$SCRATCH/rust/mailbox.bin"
   "$V810_GCC/bin/v810-readelf" -h -Ws "$SCRATCH/gnu/mailbox.elf"
   "$V810_GCC/bin/v810-readelf" --debug-dump=rawline "$SCRATCH/gnu/mailbox.elf"
   "$V810_GCC/bin/v810-readelf" --debug-dump=decodedline "$SCRATCH/gnu/mailbox.elf"
   ```

   Check ELF32 little-endian V810 (`0x9081`), DWARF 2, reset entry
   `0xfffffff0`, `_start` at `0xfff00000`, `fixture_done` at
   `0xfff00030`, and source lines at reset and start.

2. Build the unmodified PCFXemu checkout with symbols. Set `CFLAGS` in the
   environment so the makefile still appends its own includes and defines.

   ```sh
   git clone https://github.com/gameblabla/pcfxemu.git "$SCRATCH/pcfxemu"
   git -C "$SCRATCH/pcfxemu" checkout --detach 46e09734a9204c0bee09736bc54c68ba358abf55
   CFLAGS='-O0 -g3 -fno-common -fno-inline -fno-optimize-sibling-calls' \
     make -C "$SCRATCH/pcfxemu" -f Makefile.headless CC=gcc CSTD=-std=gnu11 \
     CHD=NO FAST_VIDEO=NO VIDEO_FORMAT=RGBA8888 PROFILE=0 CD_XFER_DEBUG=0
   gcc --version
   make --version
   gdb --version
   pkg-config --modversion zlib
   sha256sum "$SCRATCH/pcfxemu/pcfx-headless" "$SCRATCH/rust/"*.bin
   ```

3. Capture two cold boots of each fixture and compare. The producer creates
   each run directory and supplies the explicit runner options shown below.
   In particular, it leaves the positional media argument unset.

   ```sh
   for fixture in mailbox mailbox-io; do
     for trial in a b; do
       python3 tools/pcfx_oracle.py capture --emulator "$SCRATCH/pcfxemu/pcfx-headless" \
         --boot "$SCRATCH/rust/$fixture.bin" --scenario "$fixture" --frames 2 \
         "$SCRATCH/$fixture-$trial"
     done
     python3 tools/pcfx_oracle.py compare "$SCRATCH/$fixture-a" "$SCRATCH/$fixture-b"
   done
   ```

   The exact PCFXemu arguments, from each run directory, are:

   ```sh
   pcfx-headless --bios-dir ./pcfx.rom --save-dir ./save --pcfx \
     --disable-3d-hardware --no-fxbmp --game-patches-off all \
     --horizontal dots --analog off --chroma-filter off --vdc-phase 18 \
     --seek-audio-delay --pad 0x0000 --frames 2 --frame-csv frames.csv \
     --wav audio.wav --dump ram ram.bin
   ```

   Capture must show reset followed by the terminal branch, each expected
   memory beat, and mailbox words `58464350 00000001 0000002a`. The control
   must log one 16-bit I/O write and read at `0x0c80`, both carrying 1, plus
   one 32-bit memory read at `0x1000` carrying 0. Review the two field
   digests and audio count for each repeat before promotion. These boot
   fixtures test the capture path and leave most of video and audio idle.

4. Record the agreed manifests and rerun the offline consumer. Keep any
   PCFXemu and TopEmu disagreement open until the trace boundaries and
   reference behavior are resolved. Commit the manifest as emulator
   differential evidence.

   ```sh
   python3 tools/pcfx_oracle.py manifest \
     --pair "$SCRATCH/mailbox-a" "$SCRATCH/mailbox-b" \
     --pair "$SCRATCH/mailbox-io-a" "$SCRATCH/mailbox-io-b" \
     "$SCRATCH/oracle.manifest.json"
   cp "$SCRATCH/oracle.manifest.json" testroms/pcfx/oracle.manifest.json
   TOP_PCFX_ORACLE_DIR="$SCRATCH" cargo test -p top-content --test pcfx_oracle
   cargo test -p top-core --test pcfx_fixture
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   git diff --check
   git diff -- testroms/pcfx/oracle.manifest.json
   ```

5. Remove the disposable scratch checkout, build output, ROMs and captures
   when no longer needed.

   ```sh
   rm -r -- "$SCRATCH"
   ```

## Source references

All PCFXemu paths refer to the pin above. Confidence is high for the
interfaces and call sites from static inspection. Runtime repeatability and
cross-emulator agreement await the final pass.

- `Makefile.headless:1–44`, build profile and accurate-only CPU.
- `headless/pcfx_headless_cli.c:45–87,519–576,778–916`, options, field digest
  and capture loop.
- `headless/pcfx_headless.c:201–287,290–362,766–848,868–944`, capture
  encodings, cold boot API and RAM export.
- `shell/video/headless/video_blit.c:269–281`, presentation dimensions and pitch.
- `shell/emu/core.c:764–856,914–946,998–1108,1153–1214,2535–2559`,
  power-on state, BIOS mapping and bus handlers.
- `mednafen/hw_cpu/v810/v810_cpu.c:610–626,968–1006`,
  `mednafen/hw_cpu/v810/v810_oploop.inc:101–155`, reset and accurate dispatch.
- `mednafen/pcfx/io-handler.inc:123–134,283–296`, I/O control probe.
- `tests/fe_lab_test.py:77–95`, `tests/king_irq_state_test.py:49–54`,
  `tests/run_soundbox_v6_capture_test.sh:4–5`, examples of upstream tests.
- [Mednafen 1.32.1 source release](https://mednafen.github.io/releases/),
  `src/pcfx/pcfx.cpp:580–596,1088–1115`, accurate CPU mode.
