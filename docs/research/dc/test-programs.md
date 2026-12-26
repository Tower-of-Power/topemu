<!-- SPDX-License-Identifier: MPL-2.0 -->
# Dreamcast hardware test programs (R-08, #2930)

- **Date** 2026-12-26
- **Scope** Console tests and external vectors for [SH4-25, PVR-24, AICA-17,
  TST-01 and TST-02](plan.md). The [hardware note](README.md) names the manuals.
- **Evidence** Source and build rules inspected at the revisions below. No
  programs built or run for this survey. No hardware unknown opened or resolved.

## 1. Choosing a test

Start with the smallest check that observes the disputed property. For example,
a bad translucent polygon can be a list error or a pixel error. Check the TA
output first, then compare the blend test with the same inputs.

Every external expectation below is **`single-source`**, including an author's
reported console result. Use **`hw-measured`** only for the exact cases covered
by a published or archived run log on named hardware
([confidence rules](../../process/CLEAN-ROOM.md#confidence-levels)).
A demonstration without a baseline gives an observation. A matching pair of
emulators establishes no hardware result by itself.

| Suite | Licence of test source | What it checks | Record per case |
|---|---|---|---|
| SingleStepTests SH-4 [S] | MIT | Reicast interpreter state and data access for each encoding and PR/SZ combination present. Flat RAM, at most one data access per instruction. Excludes PREF and the MAC operations. No reliable exception or timing reference. | File and zero-based vector index, comparison category and first differing field. |
| WashingtonDC `dctest` [D] | BSD-3-Clause | `sh4div_test` compares generated division sequences with computed quotients, exercising cache maintenance before execution. `sh4tmu_test` polls for a change of whole seconds. KOS 2.0.0 increments that count in the TMU2 interrupt handler. This checks delivery indirectly and gives no interrupt latency bound. | Trial, operands, expected and actual quotient, totals. For TMU record both timestamps, loop count and verdict. |
| `sh4_mmu_test` [M] | Beerware, revision 42 | TLB misses including delay slots, instruction address errors and illegal instructions in user mode. | Menu selection, subtest, success or failure and displayed hex result where present. |
| `pvr2_mem_test` [V] | Beerware, revision 42 | Fast sample or slow full VRAM mirror check across write sizes. Channel 2 DMA to the 32- and 64-bit paths tests address interleaving and bus selection. | Path, size and verdict. Keep tick and overflow counts separate from data correctness. A blank screen during the slow pass is expected. |
| FPGA DC `dreamcast-tests` [F] | No grant found for the probes | `ta-probe` exposes list allocation, parameter writes, pointers and interrupts at checkpoints. `blend` isolates source and destination factors and both accumulation buffers using flat colours. | TA case, input checksum, list and parameter hashes, event masks and first differing word offset. For blend record page, cell, view and first differing pixel channel. |
| `dc-arm7wrestler` [A] | No grant found for the port or ARM tests. Only the Python embedding helper declares BSD-3-Clause. | ARM7DI arithmetic, flags, single and multiple transfers. The SH-4 displays the ARM results and handles input. This cannot validate AICA synthesis, the ARM clock or interrupt delivery. | Menu group, instruction, displayed failure flags and completed count. Distinguish a stalled mailbox from a failed instruction. The reported exception PC is unreliable. |
| `arm7di-tests-dreamcast` [B] | No grant found | Individual ARM instruction snippets for a CPU harness, without the SH-4 display program. For example, the ADC case accumulates flag and destination errors in R1. | File, initial state identifier and error mask at the end marker. Count separately from whole-console runs. |
| DC Stick Tester [C] | MIT | Controller condition sampling through KOS. Compare stick centre, gate reach and button transitions for a known input sequence. | Port, device, page, axis extrema, press and dropout counts. Screenshot mode supplies synthetic input and cannot test Maple. |
| 240p Test Suite, Dreamcast PVR [P] | GPL-2.0-or-later | Grid and overscan expose scaling and cropping. Mode changes expose field order and sync loss. Audio Sync relates a visible cue to sound. | Per composite, RGB and VGA cable record offered and selected modes, field cadence, visible bounds and sound offset in frames. Keep display and capture latency separate. |

### lxdream console tests [L]

The tree ships GPL v2 in `COPYING`. The headers of `testregs.c`, `testta.c`,
`testide.c`, `testrend.c`, `testyuv.c`, `testaica.c` and `testdisp.c`
explicitly allow **GPL-2.0-or-later**. No separate grant was found in the
SH-4 drivers, `testmath.c`, `testspu.c` or the case
files inspected. Do not extend the C headers to those files, the start-up
objects or the bundled libraries.

| Target | What it checks | Record |
|---|---|---|
| `testsh4`, `testmmu` | ALU, MAC, FPU, traps, slot-illegal and undefined instructions. UTLB cases distinguish ASIDs, shared mappings, misses, protection and first writes in user and privileged modes. | Group, case, access type, exception or result and totals. |
| `testmath` | Exercises FSCA, FSRRA, conversions, FIPR and FTRV. | Input and printed result or mismatch. The driver returns 1 unconditionally at the end, so the exit code gives no verdict. |
| `testdisp` | Compares NTSC and PAL line, sync and field timing against TMU2. | Mode, failing line, expected and measured intervals. This cannot establish pixel correctness or timer accuracy independently. |
| `testregs`, `testta` | Register write masks and readback. TA cases compare parameter storage, tile lists and error events. Sort DMA feeds the TA from a table. | Register address or input file and case, failing block and offset, expected and observed event masks. See [U-5234](../../unknowns/U-5234-dc-ta-mixed-clip-modes.md) for the limits of the clip cases. |
| `testspu` | G2 DMA writes to sound RAM and reads back across four channels. The success paths fall through without an explicit return value. | Channel, direction and first differing offset. Confirm the transfer independently before trusting the process result. |
| `testaica` | SH-4 loader for a separate ARM payload on stdin. It starts the ARM and handles I/O and exit requests. Instruction coverage depends entirely on the payload. | Payload hash and length, exit status, exception or timeout. Exclude the loader alone from AICA-17 pass counts. |
| `testide` | Enable, reset and packet handling. The active PIO, TOC and status cases assume particular media despite the empty-drive note. Both DMA and DMA-abort cases are stubs. | Drive state, disc hash, case and first status mismatch. Skip media cases without a matching layout. Exclude the stubs from totals. |
| `testrend`, `testyuv` | Exercise render completion and display, the latter with data sent through the YUV converter. Both read cases on standard input. | Identify the dataset, timeout or completion and output frame. Check pixels separately. Zero cases run gives no coverage. |

### KallistiOS [K]

The **KOS License (BSD-3-Clause)** applies by default to the KOS examples
below. This covers their own source. Third-party packages and assets have
their own terms. Paths are relative to `examples/dreamcast/`.

| Program | What it checks | Record |
|---|---|---|
| `basic/fpu/exc` | Self-check of FPSCR flags for underflow, overflow, division by zero and invalid operation. | Compiler FPU mode, flag and per-case verdict. |
| `basic/mmu/asid` | A switches between two mappings of one virtual address. | Button sequence and visible context after each switch. |
| `basic/dma/speedtest` | RAM and VRAM transfers, store queues and both PVR DMA paths. | Completion and MiB/s by path. Throughput alone says nothing about copied bytes. |
| `pvr/modifier_volume`, `pvr/palette/4bpp` | Move the modifier with the D-pad and toggle opaque/translucent with A. The palette demo cycles colours on an indexed texture. | Mode, position, frame and pixel differences inside and outside the volume, or palette phase and frame hash. |
| `sound/stream_lr_test` | A 440 Hz tone confined to the left channel detects swapped stereo or leakage. | Sample window, channel levels and frequency. |
| `maple`, `vmu/vmu_lcd` | Attach and detach devices, then check dynamic LCD output on each docked VMU. | Port, socket, reported functions and event order, then LCD frame hash. No flash-write coverage. |
| `cdrom/stream` | Compares DMA and PIO stream buffers from the data track found via TOC area 0. Both paths could return the same wrong bytes. | Disc and track identity, start address, read errors and first differing offset. Check against known synthetic data separately. |
| `network/ping` | Later NET smoke test of ICMP echo through the configured adapter. | On an isolated test network with the expected peer, record sent and returned sequence numbers. |

## 2. Fetch and build outside TopEmu

Use the repository name and full commit from the references. In a fresh
external directory set `repo` to `owner/name` and `rev` to its commit.
Use a separate destination for each checkout.

```sh
git clone --filter=blob:none --no-checkout "https://github.com/$repo.git" source
git -C source checkout --detach "$rev"
git -C source rev-parse HEAD
```

Compare the printed revision with the pin. Run the following recipes in the
respective source roots. They describe the upstream targets, without claiming
that a particular compiler produced a working disc.

- **[S]** Use `$TOP_CORPUS_DIR/singlestep/sh4` as the clone destination.
  Leave the `.json.bin` files intact. From TopEmu on a test host with Python 3,
  `cargo test -p top-sh7750 --test singlestep -- --ignored --nocapture`
  runs [the existing reader](../../../crates/top-sh7750/tests/singlestep.rs).
  It verifies [SHA-256](../../../corpus/singlestep/sh4.sha256), applies
  [documented exclusions](../../../corpus/singlestep/sh4.exceptions.tsv)
  and reports equal, faulting and unfit vectors separately.
- **[K]** Use the Dreamcast profile in `utils/kos-chain` (copy
  `Makefile.dreamcast.cfg` to `Makefile.cfg`, then `make` there). Configure
  `doc/environ.sh.sample` as `environ.sh` with the checkout and toolchain
  paths, run `. ./environ.sh` and `make` at the KOS root. Keep that environment
  for KOS builds. Run `make -C examples/dreamcast/maple all` for `maple.elf`,
  substituting any directory from the table.
- **[D]** Use a separate **KOS 2.0.0** environment. The timer program includes
  `arch/types.h`, absent from [K]. For the historical toolchain follow
  `utils/dc-chain/00README` (binutils 2.23.2, GCC 4.7.3, newlib 2.0.0).
  Configure and source `environ.sh` from that release's `doc/environ.sh.sample`
  and build KOS with `make`. In `dctest`, run
  `git submodule update --init external/sh4asm`, then `make all` at the root
  to build both tests. Each subdirectory yields its namesake ELF.
- **[C]** With KOS, `make all` produces `dc-stick-tester.elf`. Use a clean
  build without `make shots`.
- **[P]** With KOS and [K]'s ports checkout at `$KOS_PORTS`, run
  `make -C "$KOS_PORTS" zlib libkmg`, then
  `make -C 240psuite/Dreamcast/PVR nofftorde` in the suite for `main.bin`.
  This variant omits FFTW and DreamEye display.
- **[F]** With KOS at `/opt/toolchains/dc/kos`, set `DCTOOL` to the
  dc-tool-ip executable and `DC_IP` to the test console running dc-load.
  `DCTOOL="$DCTOOL" bash run2.sh ta-probe blend "hw=$DC_IP"` builds and
  runs both. Keep the ELFs, checksums and captures under
  `/tmp/pvr_tests/<test>/` local. Offline renderer output is a separate baseline.
- **[L]** With host build prerequisites (including pkg-config, GLib,
  libpng and libisofs) and `sh-elf` GCC/binutils on PATH, run `./configure`,
  then `make -C test testsh4 testmmu testmath testdisp testregs testta testspu testaica testide testrend testyuv`.
  Use the individual executables with dc-load. Feed `testta` one file at a
  time over stdin, starting with `test/testta.data`, then `testta2.data`
  through `testta5.data` and `testsort.data` in that directory.
  Beyond that upstream check set, run `testta6.data` separately for the
  clip cases in U-5234. Identify each case by file and ordinal because
  two cases share the number 6.4. Isolate `testta-fail.data` (mid-list
  changes, missing context and invalid inputs) with a timeout. Record
  the last completed case and any error events separately from the normal
  suite. The filename alone gives no expected verdict.
- **[M], [V]** Use `sh4-linux-gnu` GCC/binutils and `make sh4_mmu_test.elf`
  for [M]. Use `sh4-elf` GCC/binutils and `make pvr2_mem_test.elf` for [V]
  to avoid the default disc packaging step.
- **[A]** With Python 3, `arm-linux-gnueabi` binutils and `sh4-linux-gnu`
  GCC/binutils, run `make` at the root for `sh4/dc-arm7wrestler.bin`.
  The root rule names `sh4/arm7_prog.h` but writes `sh4/arm_prog.h`,
  the header the SH-4 build uses. Expect regeneration on a repeat build.
- **[B]** In a disposable checkout, `mkdir -p tmp bins`, then
  `DC_ARM_AS=arm-eabi-as DC_ARM_AFLAGS="-EL -mcpu=arm7di" DC_ARM_CC=arm-eabi-gcc DC_ARM_OBJCOPY=arm-eabi-objcopy python3 test.py`.
  This regenerates the assembly and writes individual binaries under `bins/`.

## 3. Recording a result

Follow the [external corpus convention](../../../corpus/README.md).
For TST-01 use `$TOP_CORPUS_DIR/testroms/dc/` as a proposed local staging
area. The SH-4 reader above already exists. The console recipes do not
assume a TopEmu ELF loader. A dc-load run and a MIL-CD boot are distinct
experiments. Use the same payload and record any wrapper separately.

1. Identify the suite, commit, target, toolchain versions, flags, case and
   SHA-256 of each input and built program. For a disc include layout,
   track hashes and boot method. Record BIOS revision and SHA-1, initial
   flash and VMU hashes, RTC seed, region, cable, mode and attached devices.
2. Name the baseline (console model and board revision with archived log
   identifier, suite expectation, or reference revision and configuration).
   Record the TopEmu commit, Exact or Play profile, input sequence on emulated
   ticks, stop event and timeout. Compare Exact with the baseline first,
   then Play with Exact.
3. Keep one row per case and configuration. Include the observation from
   the table, expected and actual values or hashes, first difference,
   confidence and verdict. Hash the same pixel format, dimensions, field
   and frame or the same PCM format, channel order and sample range.
   A photograph or analogue recording supports a visual or level comparison,
   never a byte comparison with the digital output.
4. Report pass, fail, timeout, skipped (missing prerequisite) or observation
   only (no baseline). Include counts and exclusions. Put the short factual
   summary in the issue or PR and link any relevant
   [unknown](../../unknowns/README.md). Keep third-party source, vectors,
   binaries, BIOS, CDI/GDI and tracks, raw logs, dumps and captures outside
   Git, issues, PRs and CI artifacts. A green CI skip proves no media result.

For uncovered cases use project-authored MPL-2.0 fixtures. Examples include
[SH-4 FPU](../../../crates/top-sh7750/tests/fpu.rs),
[TA streams](../../../crates/top-holly/tests/ta_streams.rs),
[renderer scenes](../../../crates/top-pvr2/tests/scene.rs) and
[AICA registers and samples](../../../crates/top-aica/tests/chip.rs).
A fixture proves agreement with its specified expectation. It cannot turn
an assumed timing or rounding rule into a console measurement.

## References

- \[S] [SingleStepTests/sh4](https://github.com/SingleStepTests/sh4/tree/48975cb1a9569abb5a0cba587013ea54edf79100)
  `48975cb1a9569abb5a0cba587013ea54edf79100`. `LICENSE`, `README.md:4-12,311-313`.
- \[D] [washingtondc-emu/dctest](https://github.com/washingtondc-emu/dctest/tree/702e4b2c2de5f51a78b620c2fbc2a58ec5b8e6fa)
  `702e4b2c2de5f51a78b620c2fbc2a58ec5b8e6fa`. `LICENSE`, `.gitmodules`,
  `Makefile:31-50`, `sh4div_test/sh4div_test.c:40-67,314-411`,
  `sh4tmu_test/sh4tmu_test.c:31-41,69-107`.
  [washingtondc-emu/sh4asm](https://github.com/washingtondc-emu/sh4asm/tree/019b88158b41e2c3c1cc3dd01de524d8ca597f4b)
  `019b88158b41e2c3c1cc3dd01de524d8ca597f4b`, `LICENSE` (BSD-3-Clause).
  [KallistiOS/KallistiOS v2.0.0](https://github.com/KallistiOS/KallistiOS/tree/137c2ca7ad704991c1cab991408cace63bf315f2)
  `137c2ca7ad704991c1cab991408cace63bf315f2`, `utils/dc-chain/Makefile:23-35`,
  `kernel/arch/dreamcast/include/arch/types.h:28` and
  `kernel/arch/dreamcast/kernel/timer.c:145-176`.
- \[M] [snickerbockers/sh4_mmu_test](https://github.com/snickerbockers/sh4_mmu_test/tree/4172b72a9c8d3306b1ac4263a2a9558a5dcb9740)
  `4172b72a9c8d3306b1ac4263a2a9558a5dcb9740`. `Makefile`,
  `main.c:1-10,470-472,543-650` and corresponding assembly headers.
- \[V] [snickerbockers/pvr2_mem_test](https://github.com/snickerbockers/pvr2_mem_test/tree/916a295d098ea29ba836969344d075d3c7f5624f)
  `916a295d098ea29ba836969344d075d3c7f5624f`. `Makefile`, `README.org:24-67`,
  `main.c:1-10`, `dma_tests.c:1-25,215-253`.
- \[F] [fpgadc/dreamcast-tests](https://github.com/fpgadc/dreamcast-tests/tree/cc32af9a81d510ab2099ff07ec582b353ca7e1a5)
  `cc32af9a81d510ab2099ff07ec582b353ca7e1a5`. `run2.sh:1-28,53-60,90-106`,
  `pvr-tests/blend/main.c:1-28`, `ta-tests/ta-probe/main.c:1-12`,
  `ta-tests/ta-tests/main.c:1-16`.
- \[A] [snickerbockers/dc-arm7wrestler](https://github.com/snickerbockers/dc-arm7wrestler/tree/8af66ae2e912dcdf9c7fbd81e99ea54043f9ad25)
  `8af66ae2e912dcdf9c7fbd81e99ea54043f9ad25`. `README.md:3-39`,
  `Makefile:1-10`, `arm7/Makefile`, `sh4/Makefile:1-20`, `sh4/main.c:178`,
  `arm7/source/armwrestler-ds.s:1-7,2376-2378`,
  `embed_c_code.py:5-32`.
- \[B] [emudev-org/arm7di-tests-dreamcast](https://github.com/emudev-org/arm7di-tests-dreamcast/tree/570fb9861b52111609a77d1753244399571f67f5)
  `570fb9861b52111609a77d1753244399571f67f5`. `test.py:1-87`, `tests/ADC_1.s:1-31`.
- \[C] [SirGiggles2/Dreamcast-Controller-Tester](https://github.com/SirGiggles2/Dreamcast-Controller-Tester/tree/76c3700651b58e6dedff0304276ea85e4c08ca55)
  `76c3700651b58e6dedff0304276ea85e4c08ca55`. `LICENSE`, `Makefile`,
  `README.md:9-27,49-66,99-136`.
- \[P] [ArtemioUrbina/240pTestSuite](https://github.com/ArtemioUrbina/240pTestSuite/tree/6db773d654f287bd8ac13759d27d2b41a9495568/240psuite/Dreamcast/PVR)
  `6db773d654f287bd8ac13759d27d2b41a9495568`. Under `240psuite/Dreamcast/PVR`,
  licence in `main.c:1-20` and `README.TXT:113-125`, modes and tests in
  `main.c:89-100,479-480,728,787`, targets in `Makefile:1-22,106-113`.
- \[L] [lxdream/lxdream](https://github.com/lxdream/lxdream/tree/b3575f0af9f8251ab37d08c4206d97187c8a0fcd/test)
  `b3575f0af9f8251ab37d08c4206d97187c8a0fcd`. `COPYING`, `configure.ac:473-492`.
  Under `test/`, see `README`, `Makefile.in:71-150`, the headers above,
  `sh4/testsh4.c:74-115`, `sh4/testmmu.c:102-119`, `testregs.c:218-244`,
  `testta.c:129-134,209-299`, `testspu.c:74-137`, `testide.c:4-8,458-565`,
  `testrend.c:100-146`, `testyuv.c:94-197`, `testaica.c:89-131`,
  `testmath.c:163-182`, `testdisp.c:4-8,221-308`, `testta6.data:1,288,334,384`
  and `testta-fail.data:1,145,239,272-279`.
- \[K] [KallistiOS/KallistiOS](https://github.com/KallistiOS/KallistiOS/tree/bc311e9a9c470a6c61df24e86e1465867d629c6d)
  `bc311e9a9c470a6c61df24e86e1465867d629c6d`. `doc/LICENSE.md:3-11`,
  `doc/license/LICENSE.KOS:37-70`, `utils/kos-chain/README.md:80-123`.
  In the listed example directories see each `Makefile` and
  `fpu_exc.c:52-73,108-133`, `asid.c:89-134`, `speedtest.c:40-125`,
  `modifier.c:184-189`, `4bpp.c:8-16`, `stream_lr_test.c:5-41`,
  `maple.c:30-85`, `lcd.c:49-84`, `cd-stream-test.c:150-225`, `ping.c:24-44`.
  [KallistiOS/kos-ports](https://github.com/KallistiOS/kos-ports/tree/eb864debbfdf44b0fbcc14fd2db07247b3bfb6df)
  `eb864debbfdf44b0fbcc14fd2db07247b3bfb6df`, `README.md`, `zlib/recipe.mk`
  and `libkmg/recipe.mk`.
