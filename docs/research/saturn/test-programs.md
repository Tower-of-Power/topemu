<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Saturn test programs (R-11, #2992)

Checked 2026-12-26 for [TST-01 to TST-03](plan.md). Confidence is
**community** for what the pinned programs exercise. This is a source
survey. No program was built or run and no hardware result is claimed.
A self-check tests the author's expectation. For a visual, audible or
numeric comparison, repeat the same inputs on a named console first.

## Public console programs

| Suite and revision | What it exercises | Licence of the test code | How to read the result | Recipe |
|---|---|---|---|---|
| [YabauseUT](https://github.com/Yabause/yabause/tree/7e38821dbac265490f115e163c523a939acda759/yabauseut) | SH-2 division and slave signalling, SCU interrupts, DMA and DSP, VDP1 clipping, VDP2 windows, SCSP timers, SMPC INTBACK and CD block commands | [GPL-2.0-or-later](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/main.c#L1-L18) ([COPYING](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/COPYING)) | Read each subtest's status on screen. Compare the pictures and register displays separately. | [Menu build](#yabauseut) |
| [StrikerX3/saturn-tests](https://github.com/StrikerX3/saturn-tests/tree/3a8c3cfbc6e7127a159417ee27fcaa08e8dcd3ce) | SCU DMA levels 0–2 between work RAM and VDP1 VRAM, varying stride, byte alignment and length | [MIT](https://github.com/StrikerX3/saturn-tests/blob/3a8c3cfbc6e7127a159417ee27fcaa08e8dcd3ce/LICENSE) | Compare destination bytes per direction and level. The [published console results](https://github.com/StrikerX3/saturn-tests/blob/3a8c3cfbc6e7127a159417ee27fcaa08e8dcd3ce/scu-dma/README.md#L3-L27) are for an earlier revision. | [SCU DMA](#yaul-programs) |
| [240p Test Suite, Saturn port](https://github.com/ArtemioUrbina/240pTestSuite/tree/6db773d654f287bd8ac13759d27d2b41a9495568/240psuite/Saturn/240pTestSuite) | Progressive and interlaced output, grid, drop shadow, lag counter and controller input | [GPL-2.0-or-later](https://github.com/ArtemioUrbina/240pTestSuite/blob/6db773d654f287bd8ac13759d27d2b41a9495568/240psuite/Saturn/240pTestSuite/240pSuite.c#L5-L24) ([LICENSE](https://github.com/ArtemioUrbina/240pTestSuite/blob/6db773d654f287bd8ac13759d27d2b41a9495568/LICENSE)) | Compare matched fields, grid edges and alternating shadows. Photograph the counter alongside a reference display for lag. Check button highlights. | [240p](#yaul-programs) |
| [libyaul-examples](https://github.com/yaul-org/libyaul-examples/tree/48ac623f5a6d71dfdf0ba37dd497e2985b16a35d) | Dual SH-2 notifications, SCU DSP multiply, RTC, SCSP tone, mesh, line scroll and CD reads | [MIT](https://github.com/yaul-org/libyaul-examples/blob/48ac623f5a6d71dfdf0ba37dd497e2985b16a35d/LICENSE) | Read response counts, product and clock. Compare pitch and volume, moving mesh and line displacement. For CD, check the selected file against low work RAM. | [Examples](#yaul-programs) |
| [celeriyacon/scspadpcm](https://github.com/celeriyacon/scspadpcm/tree/6508b95cf53751f51dc8a94470fe68747e6fa071) | 68000 sound driver, SCSP slots and DSP decoding, loops and generated waveforms | Zlib for both the [SH-2 test](https://github.com/celeriyacon/scspadpcm/blob/6508b95cf53751f51dc8a94470fe68747e6fa071/test.c#L1-L21) and the [68000 driver](https://github.com/celeriyacon/scspadpcm/blob/6508b95cf53751f51dc8a94470fe68747e6fa071/adp68k.c#L1-L21) | Record audio through the [repeating sequence](https://github.com/celeriyacon/scspadpcm/blob/6508b95cf53751f51dc8a94470fe68747e6fa071/test.c#L373-L391). Compare playback, loop boundaries and noise with the same samples. | [Sound test](#scspadpcm) |
| [Jo Engine regression ROM](https://github.com/johannes-fetz/joengine/tree/cf746de4bfd3a8b56452978a0fa4bfca7ccc9056/tests) | VDP1 command generation, VDP2 register state, palettes, CD file access and rendered scenes | [MIT](https://github.com/johannes-fetz/joengine/blob/cf746de4bfd3a8b56452978a0fa4bfca7ccc9056/LICENSE) | The harness reads a barcode from video. Separate assertions from comparisons with Mednafen captures in `tests/_work/results.json` or `report.html`. | [Jo Engine](#jo-engine) |
| [buhman/saturn-examples](https://github.com/buhman/saturn-examples/tree/6b85fb8303423d464eac021b5cd433a81b36ecd9) | Bare-metal [VDP1 polygon](https://github.com/buhman/saturn-examples/blob/6b85fb8303423d464eac021b5cd433a81b36ecd9/vdp1/polygon.cpp#L40-L69) and [SMPC INTBACK](https://github.com/buhman/saturn-examples/blob/6b85fb8303423d464eac021b5cd433a81b36ecd9/smpc/input_intback.cpp#L150-L221) | [MIT](https://github.com/buhman/saturn-examples/blob/6b85fb8303423d464eac021b5cd433a81b36ecd9/LICENSE) | Look for a magenta diamond. In the second program use two digital pads and check that each moves its own sprite. | [SH-2 binaries](#bare-metal-examples) |
| [razor85/libyaul_cdblock_demo](https://github.com/razor85/libyaul_cdblock_demo/tree/133e93c9fe67193e433dfcf69a59d21e3304dc6f) | CD filesystem traversal and reads from root and subdirectory through the CD block | [MIT](https://github.com/razor85/libyaul_cdblock_demo/blob/133e93c9fe67193e433dfcf69a59d21e3304dc6f/LICENSE) | Compare the [on-screen listing and two texts](https://github.com/razor85/libyaul_cdblock_demo/blob/133e93c9fe67193e433dfcf69a59d21e3304dc6f/main.cpp#L72-L98) with the input files. An assertion stops the program. | [CD demo](#cd-block-demo) |
| [Simple Saturn memory Check](https://github.com/Streetlights-are-Bright-Enough/Simple-Saturn-memory-Check/tree/e9f337a4af0fc75e68135d8331d4a90dd83d31c8) | Intended RAM and VRAM writes and reads, colour, pad, sound and sprite checks | No licence file or grant in [source](https://github.com/Streetlights-are-Bright-Enough/Simple-Saturn-memory-Check/blob/e9f337a4af0fc75e68135d8331d4a90dd83d31c8/saturn_post.c) or [README](https://github.com/Streetlights-are-Bright-Enough/Simple-Saturn-memory-Check/blob/e9f337a4af0fc75e68135d8331d4a90dd83d31c8/README.md) | The source prints pass or a failing address for memory, plus interactive displays. The author marks it untested. | None. No verified grant. |

## Fetch and build outside TopEmu

Use a fresh external directory. The commands pin the source revisions.
Build timestamps can change the output hashes.
Keep the checkout, build products, firmware and captures out of Git and CI.
For each run record the revision, toolchain, SHA-256 of every loaded file
(including disc tracks), console revision, region, video mode, inputs and
subtest. Keep skips distinct from failures. The code licences do not
establish redistribution rights for artwork, samples, SDKs or boot data.

Use Bash, `sha256sum` and [Git 2.49 or newer](https://github.com/git/git/blob/v2.49.0/builtin/clone.c#L949-L950)
for `clone --revision`. Define this helper once. The patterns select
files and directories in a sparse checkout. Output paths follow the
upstream build rules and need confirmation on the first build.

```bash
set -eu
fetch_suite() {
    local repo=$1 rev=$2 dir=$3
    shift 3
    git clone --revision="$rev" --depth=1 --filter=blob:none --no-checkout \
        "https://github.com/$repo.git" "$dir"
    test "$(git -C "$dir" rev-parse HEAD)" = "$rev"
    git -C "$dir" sparse-checkout set --no-cone -- "$@"
    git -C "$dir" checkout --detach HEAD
}
```

### YabauseUT

Use CMake 3.x (3.15 or newer), GNU Make and a big-endian `sh-elf`
GCC toolchain with newlib, G++, assembler and objcopy. Build
[Iapetus](https://github.com/cyberwarriorx/iapetus/blob/955d7c50f634cdd18722657c920987200d9ba3a5/src/iapetus.h#L1-L18) (GPL-2.0-or-later) first so
[configuration](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/CMakeLists.txt#L14-L38) does not fetch
a moving dependency. The [post-build copy](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/CMakeLists.txt#L21-L43)
needs an empty `buildcd` directory even with disc mastering off.
Use [the static library](https://github.com/cyberwarriorx/iapetus/blob/955d7c50f634cdd18722657c920987200d9ba3a5/src/CMakeLists.txt#L45-L54)
from the `src` build directory.

```bash
fetch_suite cyberwarriorx/iapetus 955d7c50f634cdd18722657c920987200d9ba3a5 iapetus \
    /CMakeLists.txt /COPYING /Platform /doc /src '!/src/bin2c.exe' '!/src/sound/driver/a.out'
fetch_suite Yabause/yabause 7e38821dbac265490f115e163c523a939acda759 yab \
    /yabauseut '!/yabauseut/src/buildcd'
mkdir -p yab/yabauseut/src/buildcd
tc="$PWD/yab/yabauseut/Platform/SegaSaturn"
cmake -S iapetus -B iap-build -DCMAKE_TOOLCHAIN_FILE="$tc" -DIAP_WANT_SNDDRV=OFF
cmake --build iap-build --target iapetus
cmake -S yab/yabauseut -B ut-build -DCMAKE_TOOLCHAIN_FILE="$tc" \
    -DCMAKE_C_COMPILER=sh-elf-gcc -DCMAKE_ASM_COMPILER=sh-elf-gcc \
    -DCMAKE_TRY_COMPILE_TARGET_TYPE=STATIC_LIBRARY \
    -DCMAKE_OBJCOPY="$(command -v sh-elf-objcopy)" \
    -DIAPETUS_INCLUDE_DIR="$PWD/iapetus/src" \
    -DIAPETUS_LIB="$PWD/iap-build/src/libiapetus.a" \
    -DWANT_BUILDCD=OFF -DWANT_AUTOMATED_TESTING=OFF
cmake --build ut-build --target YabauseUT
sha256sum ut-build/src/YabauseUT.bin
```

Load the binary at [`0x06004000`](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/shared/crt0.s#L1-L11)
and start there. Pick individual tests. [Run all tests](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/main.c#L35-L59)
and the [68k menu handlers](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/m68k.c#L46-L54) are empty.
[Status codes](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/tests.c#L261-L295) are `OK` for pass,
`BT`, `BD`, `BS` and `BI` for timing, data, size and interrupt failures,
and `NT` for no test.

- Check [DIVU and overflow IRQ](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/sh2.c#L79-L83),
  [slave input capture](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/slavesh.c#L307-L312),
  [SCU timers and direct, misaligned and indirect DMA](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/scu.c#L128-L173),
  [DSP execution and ALU](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/dsp.c#L42-L50) and
  [SCSP sound request and timers A–C](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/scsp.c#L179-L187).
- Compare [Gouraud polygon clipping](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/vdp1.c#L53-L149),
  [NBG0 and NBG1 window boundaries](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/vdp2.c#L2823-L2876)
  and the [32 INTBACK output bytes](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/smpc.c#L385-L421).
  The SMPC command timing menu entry has no implementation.
- [CD commands](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/cdb.c#L78-L128) include status, TOC,
  filters and sector transfers. The [TOC check](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/cdb.c#L364-L463)
  expects specific tracks. Skip media-dependent checks without the matching
  authorised disc. No disc recipe here. The [CD audio notice](https://github.com/Yabause/yabause/blob/7e38821dbac265490f115e163c523a939acda759/yabauseut/src/buildcd/cdda-license.txt)
  specifies CC-BY-ND-3.0 for that track alone. It does not cover the
  remaining disc fixtures.

### Yaul programs

Use GNU Make and an installed [Yaul toolchain and SDK](https://github.com/yaul-org/libyaul/blob/e509124d99ac36bda2ea4149b817cecd19068277/README.md#L127-L188)
with `YAUL_INSTALL_ROOT` set, including the menu, TGA and BCL libraries.
Each [image target](https://github.com/yaul-org/libyaul/blob/e509124d99ac36bda2ea4149b817cecd19068277/libyaul/build/build.post.iso-cue.mk#L11-L38)
produces a CUE and ISO pair. Load the CUE with its ISO alongside.

```bash
fetch_suite StrikerX3/saturn-tests 3a8c3cfbc6e7127a159417ee27fcaa08e8dcd3ce dma \
    LICENSE Makefile scu-dma
make -C dma all
sha256sum dma/scu-dma/scu-dma.{cue,iso}

fetch_suite ArtemioUrbina/240pTestSuite 6db773d654f287bd8ac13759d27d2b41a9495568 patterns \
    LICENSE 240psuite/Saturn/240pTestSuite
port=patterns/240psuite/Saturn/240pTestSuite
make -C "$port" all
sha256sum "$port"/240pSuite.{cue,iso}

examples=(cpu-dual scu-dsp smpc-rtc scsp-tone vdp1-mesh vdp2-line-scroll cd-block)
fetch_suite yaul-org/libyaul-examples 48ac623f5a6d71dfdf0ba37dd497e2985b16a35d examples \
    LICENSE "${examples[@]}"
for name in "${examples[@]}"; do
    make -C "examples/$name" all
    sha256sum "examples/$name/$name".{cue,iso}
done
```

For DMA, record both offsets, strides and length before comparing bytes.
The [240p Saturn menu](https://github.com/ArtemioUrbina/240pTestSuite/blob/6db773d654f287bd8ac13759d27d2b41a9495568/240psuite/Saturn/240pTestSuite/240pSuite.c#L580-L668)
has empty sound and audio-sync cases. For the Yaul examples, record
the following observations.

- Read both [processor response counts](https://github.com/yaul-org/libyaul-examples/blob/48ac623f5a6d71dfdf0ba37dd497e2985b16a35d/cpu-dual/cpu-dual.c#L45-L61)
  and the [DSP program counter, flags and multiplication result](https://github.com/yaul-org/libyaul-examples/blob/48ac623f5a6d71dfdf0ba37dd497e2985b16a35d/scu-dsp/scu-dsp.c#L61-L128).
- Match the [RTC](https://github.com/yaul-org/libyaul-examples/blob/48ac623f5a6d71dfdf0ba37dd497e2985b16a35d/smpc-rtc/smpc-rtc.c#L83-L109)
  to the initial console time. Use A to toggle the [tone](https://github.com/yaul-org/libyaul-examples/blob/48ac623f5a6d71dfdf0ba37dd497e2985b16a35d/scsp-tone/scsp-tone.c#L80-L137)
  and the directional pad to change octave and volume.
- Move the [mesh polygons](https://github.com/yaul-org/libyaul-examples/blob/48ac623f5a6d71dfdf0ba37dd497e2985b16a35d/vdp1-mesh/vdp1-mesh.c#L55-L98)
  separately by holding B for the second one. Compare the moving
  [horizontal displacement of NBG0 scanlines](https://github.com/yaul-org/libyaul-examples/blob/48ac623f5a6d71dfdf0ba37dd497e2985b16a35d/vdp2-line-scroll/vdp2-line-scroll.c#L29-L63)
  at the same frame.
- The [CD example](https://github.com/yaul-org/libyaul-examples/blob/48ac623f5a6d71dfdf0ba37dd497e2985b16a35d/cd-block/cd-block.c#L150-L181)
  prints the frame address, sector count and elapsed ticks. Check
  the bytes at the start of low work RAM after the read.

### scspadpcm

Use GNU Make, host G++ with libsndfile development files and the
[upstream cross tools](https://github.com/celeriyacon/scspadpcm/blob/6508b95cf53751f51dc8a94470fe68747e6fa071/Makefile#L1-L23) (`sh-elf-` and
`m68k-unknown-elf-`, GCC 4.7.4 per the [README](https://github.com/celeriyacon/scspadpcm/blob/6508b95cf53751f51dc8a94470fe68747e6fa071/README#L24-L31)).
The source notices do not establish terms for the WAVs. Use four short,
locally owned mono 44.1 kHz PCM test signals in `$SIGNALS`, named as
below. Set the WAV comment on `bugloop.wav` to `adp_loop=0` for a
[loop from the beginning](https://github.com/celeriyacon/scspadpcm/blob/6508b95cf53751f51dc8a94470fe68747e6fa071/README#L15-L19). Record the input hashes
because changing a signal changes the expected audio.

```bash
fetch_suite celeriyacon/scspadpcm 6508b95cf53751f51dc8a94470fe68747e6fa071 adpcm \
    /Makefile /README '/*.c' '/*.cpp' '/*.h' '/*.ld'
cp "$SIGNALS"/{voice,dcbiasend,bugloop,long}.wav adpcm/
make -C adpcm test.bin
sha256sum adpcm/*.wav adpcm/test.bin
```

Use a homebrew loader for [`0x06004000`](https://github.com/celeriyacon/scspadpcm/blob/6508b95cf53751f51dc8a94470fe68747e6fa071/test.ld).
The [binary target](https://github.com/celeriyacon/scspadpcm/blob/6508b95cf53751f51dc8a94470fe68747e6fa071/Makefile#L45-L66) avoids the separate boot
block whose use the author [restricts to disc recognition and booting](https://github.com/celeriyacon/scspadpcm/blob/6508b95cf53751f51dc8a94470fe68747e6fa071/README#L29-L31)
for offsets `0x100` through `0xEFF`.

### Jo Engine

Use the [upstream harness](https://github.com/johannes-fetz/joengine/blob/cf746de4bfd3a8b56452978a0fa4bfca7ccc9056/tests/README.md#L6-L52) with Python 3
and Make. Set the shell variable `JO_COMPILER` to the absolute path of
the Jo `Compiler` directory containing [`COMMON/jo_engine_makefile`](https://github.com/johannes-fetz/joengine/blob/cf746de4bfd3a8b56452978a0fa4bfca7ccc9056/tests/harness/build.py#L17-L37).
The command passes it through `--compiler-dir`. Set `MEDNAFEN` to the
absolute path of the Mednafen 1.29 executable. The [firmware search](https://github.com/johannes-fetz/joengine/blob/cf746de4bfd3a8b56452978a0fa4bfca7ccc9056/tests/harness/emulator.py#L43-L49)
checks `$(dirname "$MEDNAFEN")/firmware` first, then
`jo/Emulators/mednafen/firmware`. Use owner-supplied Saturn firmware.
Headless Linux also needs Xvfb.
The harness generates the ROM makefile, builds and runs it. The
[video report](https://github.com/johannes-fetz/joengine/blob/cf746de4bfd3a8b56452978a0fa4bfca7ccc9056/tests/README.md#L72-L90) and reference frames depend
on the emulator and toolchain. They are regression evidence only.

```bash
fetch_suite johannes-fetz/joengine cf746de4bfd3a8b56452978a0fa4bfca7ccc9056 jo \
    /LICENSE /jo_engine /tests '!/tests/golden/samples'
python3 jo/tests/run_tests.py --rom-only --jobs 1 \
    --compiler-dir "$JO_COMPILER" --mednafen "$MEDNAFEN"
```

The [built discs](https://github.com/johannes-fetz/joengine/blob/cf746de4bfd3a8b56452978a0fa4bfca7ccc9056/tests/run_tests.py#L475-L505) are under
`jo/tests/_work/build/rom/<variant>/src/game.cue` with their tracks.
Use `--full --rom-only` for the additional scene comparisons.

### Bare-metal examples

Use GNU Make on a filesystem that supports symlinks, with
[`sh2-none-elf-` GCC, G++ (C++20) and binutils](https://github.com/buhman/saturn/blob/3e6732e6737ba87f7500edc5597469106831b4bf/common.mk#L6-L24).
The examples expect the [MIT headers and startup](https://github.com/buhman/saturn/blob/3e6732e6737ba87f7500edc5597469106831b4bf/LICENSE) in a
sibling `saturn` tree. The input example also links the bundled
[GCC routines](https://github.com/buhman/saturn-examples/blob/6b85fb8303423d464eac021b5cd433a81b36ecd9/sh/lib1funcs.S#L1-L20)
(`GPL-3.0-or-later WITH GCC-exception-3.1`). Build only the
[raw programs](https://github.com/buhman/saturn/blob/3e6732e6737ba87f7500edc5597469106831b4bf/common.mk#L64-L68) to avoid the
[separate Sega objects](https://github.com/buhman/saturn/blob/3e6732e6737ba87f7500edc5597469106831b4bf/segasmp/lib/README).
The [top-level makefile](https://github.com/buhman/saturn-examples/blob/6b85fb8303423d464eac021b5cd433a81b36ecd9/Makefile#L203-L204)
always includes both DSP makefiles, even for these two targets.

```bash
fetch_suite buhman/saturn 3e6732e6737ba87f7500edc5597469106831b4bf saturn \
    /LICENSE /common.mk /start.cpp '/*.lds' '/*.h'
fetch_suite buhman/saturn-examples 6b85fb8303423d464eac021b5cd433a81b36ecd9 bare \
    LICENSE Makefile saturn sh vdp1/polygon.cpp smpc/input_intback.cpp \
    scu-dsp/scu-dsp.mk scu-dsp/advent/advent.mk
make -C bare vdp1/polygon.bin smpc/input_intback.bin
sha256sum bare/vdp1/polygon.bin bare/smpc/input_intback.bin
```

Load the two raw binaries separately at [`0x06010000`](https://github.com/buhman/saturn/blob/3e6732e6737ba87f7500edc5597469106831b4bf/sh2.lds#L9-L19).

### CD block demo

Use a separate environment with the [2020 Yaul build rules](https://github.com/yaul-org/libyaul/blob/576923008813a1860cb2c15ec1754444f4901744/libyaul/common/post.common.mk#L77-L91)
and a C++14 cross compiler. Set `YAUL_2020` to the absolute path of a
dedicated, writable [toolchain installation](https://github.com/yaul-org/libyaul/blob/576923008813a1860cb2c15ec1754444f4901744/README.md#L42-L99)
with `bin/sh2eb-elf-gcc` and `bin/sh2eb-elf-g++`. Use paths without spaces.
The [makefile](https://github.com/razor85/libyaul_cdblock_demo/blob/133e93c9fe67193e433dfcf69a59d21e3304dc6f/Makefile)
uses `pre.common.mk` and `post.common.mk`. The selection excludes
`cd/A.BIN` and leaves out the root-level `cdblock_demo.cue`.
The SDK [builds both from source](https://github.com/yaul-org/libyaul/blob/576923008813a1860cb2c15ec1754444f4901744/libyaul/common/post.common.mk#L181-L194).

```bash
fetch_suite yaul-org/libyaul 576923008813a1860cb2c15ec1754444f4901744 sdk-2020 \
    /LICENSE /Makefile /env.mk /yaul.env.in /libyaul /libbcl /libtga /tools
source sdk-2020/yaul.env.in
export YAUL_INSTALL_ROOT="${YAUL_2020:?set the 2020 toolchain path}"
export YAUL_BUILD_ROOT="$PWD/sdk-2020" YAUL_CDB=0
make -C sdk-2020 install-release
make -C sdk-2020 install-tools
fetch_suite razor85/libyaul_cdblock_demo 133e93c9fe67193e433dfcf69a59d21e3304dc6f cd-demo \
    /LICENSE /Makefile '/*.cpp' '/*.h' /cd '!/cd/A.BIN'
make -C cd-demo all
sha256sum cd-demo/cdblock_demo.{cue,iso}
```

## Other leads checked

| Lead | Evidence and result channel | Why there is no recipe |
|---|---|---|
| celeriyacon's other probes | [Ymir credits](https://github.com/ymir-emu/Ymir/blob/e12c8689a1fb8d85d679315abc815a6add9fd310/apps/ymir-sdl3/src/app/ui/windows/about_window.cpp#L559-L567) name `cdbtest`, `memtimes`, `misctest`, `scsptest`, `scutest`, `sh2test`, `smpctest` and `vdp2test`. [Ymir v0.1.8](https://github.com/ymir-emu/Ymir/releases/tag/v0.1.8) describes CD, SMPC, SH-2 and video timing tests. The Mednafen debug port carries progress and error messages. | No public release with a licence found in the [author's repositories](https://github.com/celeriyacon?tab=repositories) or [Mednafen test tree](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/tests). Neither emulator's licence establishes a grant for these probes. |
| Saturn FPGA work | [Saturn_hw](https://github.com/srg320/Saturn_hw/tree/ee329ee81be43125d6391b1581478f303950677d) includes SCU bus and DMA traces, VDP1 drawing captures and VDP2 timing logs. Read as waveforms. | No corresponding licensed console test suite identified there or in the [MiSTer core tree](https://github.com/MiSTer-devel/Saturn_MiSTer/tree/964714a0655ca10321c735da2dfb7d828d9966e0). |
| [saturn-audio-tests](https://github.com/atdean/saturn-audio-tests/tree/78c82038a762b1895be49e1117ba6adc993f6d6d) | The `main` tree contains Jo Engine and compiler files. The [`proj-restructure` entry point](https://github.com/atdean/saturn-audio-tests/blob/7d365221bebcff2841fbd59d1f7e005611305fae/src/main.c) draws a sprite. | [MIT](https://github.com/atdean/saturn-audio-tests/blob/78c82038a762b1895be49e1117ba6adc993f6d6d/LICENSE), but no audio probe or result to read at these revisions. |

The SH-4 subset and 68000 single-step vectors already used by the CPU
crates are host inputs. They cannot check Saturn bus arbitration or
interrupt routing. Keep the two-processor timing programs and both DSP
vector sets in [TST-04 and decision D18](plan.md). The examples above
do not establish exhaustive single-step behaviour.
