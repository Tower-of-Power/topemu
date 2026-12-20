<!-- SPDX-License-Identifier: MPL-2.0 -->
# Atari Lynx test ROMs

## Mailbox fixture

Build the project-authored 65SC02 fixture from the repository root with the
[pinned cc65 toolchain](../../docs/tools/CC65-LYNX.md). `OUT_DIR` must point
outside the checkout. Use `TOP_LYNX_CC65` if you installed to a custom prefix.

```sh
tools/build-cc65.sh
OUT_DIR=/tmp/topemu-lynx-mailbox testroms/lynx/build.sh
```

| File | Format | Entry |
| --- | --- | --- |
| `mailbox.lnx` | 64-byte LNX header and one 256 KiB bank with the cc65 pre-encrypted cartridge bootstrap | `$0200`, after cartridge boot |
| `mailbox.lnx.dbg` | `ld65 --dbgfile` v2 symbols and source line spans for `mailbox.lnx` | — |
| `mailbox.o` | BLL executable with a 10-byte `BS93` load header | `$0400`, after loading to RAM |
| `mailbox.o.dbg` | `ld65 --dbgfile` v2 symbols and source line spans for `mailbox.o` | — |

Debug info is emitted into the separate `.dbg` sidecars (`ca65 -g` and `ld65 --dbgfile`)
without changing a single byte of `mailbox.lnx` or `mailbox.o`.

Both variants clear the completion byte, write a mailbox version and a binary
addition result, then publish the completion byte and loop. Once complete,
RAM `$0080`–`$0084` reads `54 4F 50 01 42` (`TOP`, version 1, result `$42`).
Observe the write of `$54` to `$0080` to distinguish completion from stale
RAM. The program has no display output.

To compare two clean builds from the same checkout and tool prefix:

```sh
fixture="$(pwd)/testroms/lynx/build.sh"
(
    set -e
    scratch=$(mktemp -d /tmp/topemu-lynx-verify.XXXXXXXX)
    trap 'rm -rf -- "$scratch"' EXIT
    cd "$scratch"
    OUT_DIR="$scratch/run1" "$fixture"
    OUT_DIR="$scratch/run2" "$fixture"
    cmp run1/mailbox.lnx run2/mailbox.lnx
    cmp run1/mailbox.o run2/mailbox.o
    sha256sum run1/mailbox.lnx run1/mailbox.o run2/mailbox.lnx run2/mailbox.o
)
```

## Public hardware tests

The [SHA-1 manifest](../../corpus/testroms/lynx.sha1) identifies the exact
published binaries. Store them outside the checkout under the layout in the
[corpus README](../../corpus/README.md#atari-lynx-test-roms).

### drhelius/lynx-tests

[Source at `b583dc43d532d3c41563a6fa35420614fbcead89`](https://github.com/drhelius/lynx-tests/tree/b583dc43d532d3c41563a6fa35420614fbcead89),
[MIT](https://github.com/drhelius/lynx-tests/blob/b583dc43d532d3c41563a6fa35420614fbcead89/LICENSE).
The files below are at the root of `lynx-tests-1.4.9.zip` from
[release 1.4.9](https://github.com/drhelius/lynx-tests/releases/tag/1.4.9).
Each directory contains the test source and corresponds to the same-named ROM.
The upstream README describes the individual checks and the source defines
their expected bytes. The fixed checks ordinarily report `PASS`, with the
CPU model row reporting the recognized `LYNX 1` or `LYNX 2` result. Diagnostic
bytes are displayed below the tests.

| Source directory | Release path | Checks and expected observations |
| --- | --- | --- |
| `cpu/` | `cpu.lnx` | IRQ entry latency and decimal flag handling, BCD arithmetic, BRK return address, indirect JMP across a page, reserved NOPs and model-specific bit instructions. |
| `page-mode/` | `page-mode.lnx` | Timer 6 counts for reserved NOPs, immediate loads and absolute reads with page mode on and off. |
| `timers/` | `timers.lnx` | CTLB readback and DONE clearing, one-shot and reload, IRQ delivery and a timer-to-timer link. |
| `timers2/` | `timers2.lnx` | Shared divider phase and IRQ order, Timer 4 phase, register-access contention and linked software clocks. |
| `refresh-rate/` | `refresh-rate.lnx` | Interactive LCD checkerboard for measuring horizontal and vertical timing. A/B changes Timer 0, up/down changes PBKUP, left/right changes Timer 2. Option 1 restores 158, 41 and 104 respectively. |
| `sdoneack/` | `sdoneack.lnx` | Suzy completion acknowledgement, CPU sleep and early IRQ wake, plus bus permission changes. The diagnostic pair records state flags and Timer 6 wake counts. |
| `sprites1/` | `sprites1.lnx` | Literal sprite timing over four source depths and horizontal scale factors. |
| `sprites2/` | `sprites2.lnx` | Pixel alignment, offscreen and edge clipping, horizontal flip and vertical scale at the display boundary. |
| `sprites3/` | `sprites3.lnx` | Framebuffer and collision-buffer CRCs for all eight sprite operation types, with transparent, boundary, shadow and ordinary pens. |
| `sprites4/` | `sprites4.lnx` | Packed RLE and literal inputs, collision depository, XOR, linked control blocks and display-DMA contention. |
| `sprites5/` | `sprites5.lnx` | Two-axis zoom and signed stretch and tilt, alone and in combination. |
| `math/` | `math.lnx` | Signed and unsigned multiply, accumulation and overflow, sign-latch and `$8000` behavior, divide and divide-by-zero, and operation latency. |
| `memio/` | `memio.lnx` | Mikey palette register widths and Suzy sprite register readback and aliases. |
| `uart/` | `uart.lnx` | TXEMPTY and TXRDY timing for idle and queued sends, IRQ timing and break release at four baud rates. |
| `uart2/` | `uart2.lnx` | Overrun, parity and ninth-bit modes, live control changes, a full transmit register and level-sensitive UART IRQ. |
| `uart3/` | `uart3.lnx` | Single-console self-echo without a cable, including latency, echo ordering, burst overrun and parity. |
| `uart4/` | `uart4.lnx` | Run on two consoles joined by a ComLynx cable. Checks peer burst reception, own echo, collision recovery, half-duplex behavior and receiver parity. The final diagnostic byte identifies the master (`01`) or slave (`00`). |
| `audio/` | `audio.lnx` | Channel 0 control, one-shot and integration behavior, LFSR period, clipping and long-run consistency. |
| `audio2/` | `audio2.lnx` | Timer and audio links, live prescaler, feedback and LFSR changes, and zero-volume output. |

Hardware evidence published upstream:

- **CPU page mode.** The [page-mode guide](https://github.com/drhelius/lynx-tests/blob/b583dc43d532d3c41563a6fa35420614fbcead89/lynx-page-mode.md)
  describes the Lynx II [100 MHz logic-analyzer capture](https://github.com/drhelius/Gearlynx/blob/29d44b8045c45575d1b587188a3d3d2b8dc56ea9/tests/logic-analyzer/lynx2-mikey-page_mode.dsl).
  The guide treats the controlled `page-mode` ROM tests as complementary
  evidence. The capture has no documented association with an exact ROM hash.
- **LCD timing.** The [video guide](https://github.com/drhelius/lynx-tests/blob/b583dc43d532d3c41563a6fa35420614fbcead89/lynx-video-timing.md)
  describes measurements from `refresh-rate` and the [Lynx II capture set](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9/tests/logic-analyzer),
  including the [default 158/41/104 settings](https://github.com/drhelius/Gearlynx/blob/29d44b8045c45575d1b587188a3d3d2b8dc56ea9/tests/logic-analyzer/lynx2-mikey-refresh_rate-158_041_104.dsl).
  The traces identify settings but do not pin a ROM hash.
- **Timers and sprites.** The [timer guide](https://github.com/drhelius/lynx-tests/blob/b583dc43d532d3c41563a6fa35420614fbcead89/lynx-timers.md)
  reports observed timer results. The [sprite guide](https://github.com/drhelius/lynx-tests/blob/b583dc43d532d3c41563a6fa35420614fbcead89/lynx-sprite-performance.md)
  publishes Lynx I and II measurements for the sprite workloads. These are
  reported measurements rather than raw captures assigned to exact ROM hashes.
- No separately published, ROM-identified hardware capture was verified for
  `cpu`, `sdoneack`, `math`, `memio`, `uart` through `uart4`, `audio` or `audio2`.
  The release ROMs' built-in expectations remain the upstream authors' checks.

### AtariLynx programming tutorial probes

[Source and binaries at `04b6c588370d8bd41a01a1f5379d7c8ea8e8b6e3`](https://github.com/AtariLynx/programming-tutorial/tree/04b6c588370d8bd41a01a1f5379d7c8ea8e8b6e3).
The upstream tree states no licence for these samples. Use the original files
for local comparison. They are interactive probes, with no machine-readable
pass signal or verified capture tied to these binary hashes.

| Upstream path | Expected observation |
| --- | --- |
| `interrupts/tutorial-interrupts.lnx` | An interrupt handler increments a counter and writes it into the palette, producing a recurring colour change. |
| `math/tutorial-math.lnx` | Shows multiply and divide results, divide-by-zero handling, division busy-loop iteration counts by divisor, and early versus completed result reads. |
| `serial/tutorial-serial.lnx` | Shows received bytes and status from an external ComLynx serial sender configured for 300 baud with even parity. |
