<!-- SPDX-License-Identifier: MPL-2.0 -->
# Measuring Mega Drive performance

`top-bench` runs the native MD session headlessly, with software video, PCM and the normal field digests. The default `dual` fixture runs both CPUs. `idle` stops the 68000. Both programs are generated from the repository's test cartridge helpers. For a game, name its SHA-1 and put the uncompressed image in `$TOP_BENCH_CORPUS/<sha1>.bin`. The loader checks the hash before execution. To measure Virtua Racing with the SVP internal ROM, set `TOP_BENCH_SVP_IROM` to the owner's firmware file. An SVP run without firmware uses the native loader's cartridge-boot fallback and has a different baseline. Images and firmware stay outside git.

```sh
cargo build --locked --release -p top-bench
target/release/top-bench dual --json baseline.json
target/release/top-bench dual --compare baseline.json --threshold 3
TOP_BENCH_CORPUS=/path/to/private/cartridges target/release/top-bench "$sha1"
```

The `ngpc` and `ngp` workloads measure the Neo Geo Pocket Color and Neo Geo Pocket; see [Neo Geo Pocket](#neo-geo-pocket).

## Protocol

Linux chooses the first logical CPU in the caller's affinity mask and pins the benchmark's main thread with util-linux `taskset`. Prefix the command with `taskset -c 5` to select CPU 5 explicitly. Run comparison builds on the same host, CPU, compiler and release settings. On each launch the machine powers on with the early NTSC board and untouched controllers. It warms up for 120 fields, saves the start state and measures the next six fields. Change these lengths with `--warmup` and `--fields`. Both must be positive. The normalization uses actual elapsed emulated ticks divided by the session's tick rate, including fields that contain a video-mode change.

Three passes cover the same interval. `--wall-only` skips PMU collection (and its expensive per-scope kernel calls) for repeated timing experiments. `--exhaustive` selects the original per-boundary wall clock path for before/after overhead comparisons. Both still verify the final state and digests against plain Play.

1. Plain Play measures the total user instructions and elapsed host time with no stage hooks. Use this row for overall capacity. `--compare` holds this total to the threshold as well as each stage row, when the baseline has it.
2. Profiled Play measures exclusive stage instructions. On Linux, only the event for the current stage runs. On a nested call, the parent event stops until the child returns. Each event counts user-mode instructions on the benchmark thread via `perf_event_open`. Other threads, kernel work, and time preempted retire no instructions for that event. Counts come from disabled events at the end of the run. Denied, unavailable or multiplexed counters yield an unavailable result for the whole measurement.
3. A separate replay estimates exclusive stage wall time with sparse adjacent boundary pairs and the PMU disabled, using the same sampler as live Play. The Profiled Play wall row times the whole replay, including bookkeeping between exclusive stage scopes. It excludes restoring the starting slot and verifying the final state. Wall times include preemption and depend on host load. Both profiled passes must match the plain final state, field digests and output width. The deterministic stage work must also match between replays.

Live/sampled wall estimates are scaled to the measured whole interval, so their bars partition the field. Work counts remain exhaustive and deterministic. Low-frequency host/root intervals are always timed; other leaf segments are sampled at a changing stride (128–383 boundaries), extrapolated by their observed segment counts and calibrated against the field total. Short-stage estimates have sampling noise; use `--exhaustive` for precise offline stage attribution.

The per-stage instruction counts are measured in the exhaustively instrumented binary. Hook calls, work accounting and changed compiler inlining have a cost, particularly on very short bus and DSP entries. Their sum can exceed plain Play. The plain control makes this overhead visible. The measured emulated interval stays fixed even when collecting the SVP counters takes several minutes. On macOS, Windows, and Linux without a usable PMU, wall time and deterministic work remain available. Comparison requires hardware counts.

## Reading the rows

| Stage | Deterministic work per measured window | Scope |
|---|---|---|
| 68000, Z80 | Instructions retired | CPU execution, with measured bus calls charged separately |
| VDP rendering | Dots emitted | Dot sampling, render spans and output |
| VDP timing / registers | Device change edges reaching the VDP update | DMA master, VDP port effects and timing updates |
| YM2612 | Operator slots delivered | FM advancement and slot accumulation |
| PSG | Master ticks advanced | PSG generation and native channel sampling |
| Mixer / FIR | Stereo PCM frames produced | Resampling, FIR, board mix and output |
| SVP | DSP clock edges serviced | DSP execution, including a wait handled at an edge |
| Scheduler / bus | Bus requests | Scheduler dispatch, arbitration, bus callbacks and remaining machine work |
| Presentation | — | Native field capture, canonical digests, resolution and software output |
| Frontend, Performance panel, Idle / pacing | — | Desktop-only work. The headless benchmark has no window or pacer. |

The JSON stores raw work and host instruction counts, normalized instructions per emulated second and mean milliseconds per field. Use `vdp_columns` to identify H32 or H40 at the end of the run. The separate `width` field describes the final resolved output, which can include multiple raster grids. The desktop measures host submission and waiting on its own threads. GPU execution is asynchronous.

## Budgets

Save a known-good release report with `--json`. A row's optional `budget` is an absolute upper bound in host instructions per emulated second. The relative ceiling is the baseline value times `1 + threshold / 100`. The default threshold is 3%. Either ceiling being exceeded fails the command and names every failing stage. A zero baseline flags newly observed work. A different workload, firmware, duration, target, logical CPU, final state or set of stages makes the reports incompatible.

A proposed release gate is to baseline the two redistributable fixtures on the designated profiling host, repeat each to establish variation, then run `--compare` with reviewed budgets. Corpus rows can be run privately. The existing merge gate continues to use its existing benchmarks.

## Several machines on one bench

`top-bench bench:A+B` measures what the bench of [ADR-0040](../adr/0040-multi-machine-bench.md) costs (§2.13). It runs each machine alone on its own core thread and then all of them on one bench thread. Both go through `top-runtime` with software video, the null sound device and rewind off. The machines are `idle`, `dual`, `gb`, `a7800-dma` or the SHA-1 of a Mega Drive cartridge in the corpus; there can be more than two, and the same one twice.

```sh
taskset -c 5 target/release/top-bench bench:dual+gb --fields 600 --json bench.json
taskset -c 5 target/release/top-bench bench:dual+gb --fields 600 --compare bench.json
```

A clock that never waits makes the threads run flat out. The threads read their own counters when emulated time enters and leaves the window. `--warmup` and `--fields` count sixtieths of an emulated second here, for every machine. Time is processor time of the measured thread on Linux and wall time elsewhere.

The output gives host seconds per emulated second for each machine alone and for the bench. It then compares the bench with the sum of the machines. The bench must stay under one on a single core. The longest single machine is the lower limit for a bench that would run its machines in parallel. The report has one stage per machine and one for the bench; its `state` is always `0`, because the threads stop wherever they are.

## ColecoVision

The four Exact workloads run the same synthetic cartridge and reset and
interrupt vectors. They need no external files. The Z80A polls the first
controller between video interrupts. At each interrupt it redraws a tile
across the screen and changes the console tone. With a Super Game Module
fitted, the same port writes also enable module RAM and a second tone on
the AY-3-8910.

| Console | Stock | Super Game Module | Ticks per field |
| --- | --- | --- | ---: |
| 60 Hz | `coleco-ntsc` | `coleco-sgm-ntsc` | 2,688,120 |
| 50 Hz | `coleco-pal` | `coleco-sgm-pal` | 3,211,380 |

```sh
target/release/top-bench coleco-ntsc --fields 60 --json coleco-ntsc.json
target/release/top-bench coleco-ntsc --fields 60 --compare coleco-ntsc.json
target/release/top-bench coleco-sgm-pal --fields 50 --wall-only
```

Each run measures one pass through the session, including software video,
48 kHz PCM and field digests. The single Exact row counts elapsed machine
ticks after warm-up at 161,079,525 ticks per second. The report identifies
the cartridge and the vectors separately and hashes the machine at the end
of the measured interval. Use a separate baseline for each workload.
`--compare` needs hardware instruction counts. With `--wall-only`, divide
the field duration in milliseconds (16.69 or 19.94) by the reported
milliseconds per field to get the multiple of real time.

## WonderSwan

`wswan` runs an original cartridge on the monochrome WonderSwan (ASWAN).
`wswan-color` runs its packed four-bit counterpart on the WonderSwan Color
(SPHINX). Neither needs firmware or external media. The V30MZ polls the
scanline counter and scrolls a tiled background one pixel per field behind
64 sprites. A wave channel plays a 500 Hz tone with different left and
right levels.

```sh
taskset -c 3 target/release/top-bench wswan --warmup 120 --fields 600 --json wswan.json
taskset -c 3 target/release/top-bench wswan --warmup 120 --fields 600 --compare wswan.json --json wswan-repeat.json
taskset -c 3 target/release/top-bench wswan-color --warmup 120 --fields 600 --json wswan-color.json
taskset -c 3 target/release/top-bench wswan-color --warmup 120 --fields 600 --compare wswan-color.json --json wswan-color-repeat.json
```

Each Exact row measures one pass through the session with 224 × 144 software
video and 48 kHz stereo PCM. Warm-up includes the first picture, which ends
after 145 lines. Each subsequent field takes 159 lines, or 162,816 ticks
at 12,288,000 Hz. The report counts those ticks as work and hashes the
machine at the last measured cut, outside the timed interval.

Divide the field budget of 13.25 ms by `plain_ms_per_field` for the
multiple of real time. Divide the row's `host_instructions` by `fields`
for instructions per field. Use a separate baseline for each cartridge.
`--wall-only` skips the hardware counters that `--compare` needs.

### PERF1 results and Play decision

On 2026-12-27 Shiki ran the commands above in sequence on logical CPU 3
of an Intel N100, with Linux 7.3.10-6-omarchy x86-64 and rustc 1.98.1.
The locked release build used commit `d93215fe5`. Each measured window
covered 97,689,600 ticks (7.95 emulated seconds).

| Workload | Run | ms/field | × real time | Host instructions/field |
| --- | --- | ---: | ---: | ---: |
| `wswan` | Baseline | 0.8581 | 15.44 | 9,944,901 |
| `wswan` | Repeat | 0.8474 | 15.64 | 9,944,901 |
| `wswan-color` | Baseline | 0.7982 | 16.60 | 9,386,330 |
| `wswan-color` | Repeat | 0.7701 | 17.21 | 9,386,334 |

Both repeats passed `--compare` at the default 3% threshold. Each matched
its baseline's final state hash, `4210d876277fd493` on WonderSwan and
`4ab37a4c9a81e39d` on WonderSwan Color.

**Keep Exact as the only profile.** The slowest run used 6.5% of the field
budget. These two headless scenes give no reason to add a Play path.
They do not establish worst-case costs for other cartridges or the desktop.

## Odyssey² and Videopac+ G7400

`odyssey2` runs a synthetic 2 KiB cartridge and 1 KiB vector stub on the
NTSC Magnavox Odyssey² (Intel 8048 + 8244). `videopac-plus` runs its PAL
Philips Videopac+ G7400 counterpart (Intel 8048 + 8245 + Thomson
EF9340/EF9341 + 8243 colour decoders). Neither needs stock firmware,
character ROMs or external media.

Both workloads drive active horizontal, ninth-line and vertical grid
segments with dot grid enabled, four animated sprites (normal/double size,
half-shift and even-row shift), all twelve single characters, all four quad
characters, full collision detection (`$A2 = $FF`), fast-rate 24-bit shift
sound and continuous `MOVX` polling of live beam Y (`$A4`). On
`videopac-plus`, the cartridge also programs a 10-slice extended glyph
(`$A0`) in the 2 KiB board glyph RAM, fills all 24 regular rows and top
service row 31 of the EF9340 page (40 columns each) with alternating
internal semigraphic ROM tiles and that extended-RAM glyph, composites
the 8245 foreground over the EF9340 layer via transparent black (`P7`) with
bright `CX` overlap hues (`P5`), and advances the EF9340 vertical scroll
origin `Y0` on every vertical blank.

```sh
taskset -c 3 target/release/top-bench odyssey2 --warmup 120 --fields 600 --json odyssey2.json
taskset -c 3 target/release/top-bench odyssey2 --warmup 120 --fields 600 --compare odyssey2.json --json odyssey2-repeat.json
taskset -c 3 target/release/top-bench videopac-plus --warmup 120 --fields 600 --json videopac-plus.json
taskset -c 3 target/release/top-bench videopac-plus --warmup 120 --fields 600 --compare videopac-plus.json --json videopac-plus-repeat.json
```

Each Exact row measures one pass through `Odyssey2Session` with 365 × 243
software video and 48 kHz PCM. Warm-up absorbs the initial partial field
starting at half dot 1. Field cuts round up to a machine cycle (60 ticks on
NTSC at 945,000,000/44 Hz; 532,020 ticks on G7400 at 209,651,348,000 Hz).
Nominal field budgets are 16.715 ms (`odyssey2`, 358,995 ticks/field,
215,397,000 ticks or 10.03 emulated seconds over 600 fields) and 20.121 ms
(`videopac-plus`, 4,218,326,040 ticks/field, 2,530,995,238,620 ticks or
12.07 emulated seconds over 600 fields). The report stores the rounded tick
rate in `hz` (`21,477,273` on NTSC) while computing `instructions_per_second`
from the exact rational rate, records the synthetic 1 KiB vector stub in
`firmware_sha1`, counts elapsed ticks as work and hashes the machine at the
last measured cut, outside the timed interval.

Divide the nominal field budget (16.715 ms or 20.121 ms) by
`plain_ms_per_field` for the multiple of real time. Divide the row's
`host_instructions` by `fields` for instructions per field. Use a separate
baseline for each workload. `--wall-only` skips the hardware counters that
`--compare` needs.

### PERF results and Play decision

On 2026-12-27 Shiki ran the commands above in sequence on logical CPU 3 of
an Intel N100, with Linux 7.3.10-6-omarchy x86-64 and rustc 1.98.1. The
locked release build used commit `027ea198c`. The 600-field windows covered
215,397,000 ticks (10.03 emulated seconds) on `odyssey2` and
2,530,995,238,620 ticks (12.07 emulated seconds) on `videopac-plus`.

| Workload | Run | ms/field | × real time | Host instructions/field |
| --- | --- | ---: | ---: | ---: |
| `odyssey2` | Baseline | 3.1555 | 5.30 | 37,571,231 |
| `odyssey2` | Repeat | 3.1230 | 5.35 | 37,571,229 |
| `videopac-plus` | Baseline | 4.2589 | 4.72 | 47,833,377 |
| `videopac-plus` | Repeat | 4.2553 | 4.73 | 47,832,760 |

Both repeats passed `--compare` at the default 3% threshold. Each matched
its baseline's final state hash, `9b95979f43b2aa46` on Odyssey² and
`8b973a01aa1701c3` on Videopac+ G7400.

**Keep Exact as the only profile.** The slowest run (`videopac-plus`,
4.2589 ms/field) used 21.2% of its 20.121 ms field budget (4.72× real
time), and NTSC Odyssey² used 18.9% of its 16.715 ms budget (5.30× real
time). These headless scenes give no reason to add a Play path. Reconsider
Play if a representative add-on or desktop workload exceeds the budget on a
target host.

## FM Towns Marty

`marty` runs a synthetic 256 KiB System ROM on the standard 2 MiB FM Towns
Marty console (`Model::Console`, `Enhancements::STOCK`). It needs no retail
firmware, disc image or floppy image.

The reset stub switches the 16 MHz 80386SX into 32-bit flat protected mode,
copies the program into Main RAM (`01_0000h`), and drives all major
subsystems simultaneously:

- **CRTC two-layer video:** 15 kHz 256 × 240 active scanout (`HST = 1819`,
  1,820 clocks/line at 315/11 MHz) compositing a 4-bit Layer 0 repeating
  16-pixel vertical stripe pattern (scrolling `FA0` one unit per field) behind
  a 16-bit Layer 1 sprite page.
- **Sprite engine:** 64 non-overlapping 16 × 16 sprites (`entries 960..1024`)
  alternating 4-bit colour-table and direct 16-bit `FLIP_X` patterns, with
  double-buffered half clears and flips every field, global X offset updates
  and live Sprite RAM attribute toggles.
- **FM and PCM sound:** YM3438 sustained 4-operator Algorithm 4 FM synthesis
  with per-field F-num modulation plus RF5C68 stereo two-channel PCM
  (651 Hz left-heavy and 977 Hz right-heavy), mixed through the board gates
  and filters to 48 kHz stereo output.
- **Active 386SX main loop:** continuous 16-dword Main RAM ALU slices and
  free-running microsecond counter (`0026h`) polls between vertical sync
  pulses (`FDA0h` bit 0); the processor never halts.

```sh
taskset -c 3 target/release/top-bench marty --warmup 120 --fields 600 --json marty.json
taskset -c 3 target/release/top-bench marty --warmup 120 --fields 600 --compare marty.json --json marty-repeat.json
```

Each Exact row measures one pass through `MartySession` with 256 × 240
software video and 48 kHz stereo PCM (800.8 frames per field). Each
television field spans 262.5 lines, or 576,576,000 ticks at
34,560,000,000 Hz (exact `1001/60,000` s = 16.683 ms/field; 600 fields =
345,945,600,000 ticks or 10.01 emulated seconds). The report records the
synthetic System ROM SHA-1 in both `sha1` and `firmware_sha1`, counts
elapsed ticks as work and hashes the machine at the last measured cut,
outside the timed interval.

Divide the nominal field budget (16.683 ms) by `plain_ms_per_field` for the
multiple of real time. Divide the row's `host_instructions` by `fields` for
instructions per field. `--wall-only` skips the hardware counters that
`--compare` needs.

### PERF1 results and Play decision

On 2026-12-27 Shiki ran the commands above in sequence on logical CPU 3 of
an Intel N100, with Linux 7.3.10-6-omarchy x86-64 and rustc 1.98.1. The
locked release build used commit `242599605` (synthetic System ROM SHA-1
`3c17fa57c80a16d014dd4c9d3e36f97f6bcd7b15`). Each 600-field measured window
covered 345,945,600,000 ticks (10.01 emulated seconds at 34,560,000,000 Hz,
nominal field budget 16.683 ms).

| Workload | Run | ms/field | × real time | Host instructions/field | Host instr/emu s |
| --- | --- | ---: | ---: | ---: | ---: |
| `marty` | Baseline | 15.9067 | 1.05 | 184,979,139 | 11,087,660,671 |
| `marty` | Repeat | 16.2259 | 1.03 | 184,978,961 | 11,087,650,002 |

The repeat passed `--compare` at the default 3% threshold (`-0.000096%`
instruction delta) and matched the baseline's final state hash,
`f8c7f6e0a943fa92` (`17926568286544460434`).

**Build a Play profile (`PLAY1` / `PLAY2`), keeping Exact as the reference
engine.** Even headlessly with a 256 × 240 15 kHz scene and no CD-ROM DMA
or desktop presentation overhead, Exact consumed 95.3%–97.3% of the
16.683 ms field budget on Intel N100 (1.03×–1.05× real time, leaving only
0.46–0.78 ms/field of margin). That leaves no headroom for desktop video
presentation, audio pacing, 640 × 480 high-rate modes, CD-ROM transfers, or
heavier retail titles. `PLAY1` (predecoded 386SX blocks) and `PLAY2` (line
renderer with fallback to Exact) are justified for Milestone 5 under
`docs/process/FAST-PATHS.md`: derived from the Exact model, guarded, and
tested against Exact before being offered. Exact remains the reference
engine and the required profile for Hardcore, Ranked, and Verify integrity
claims.

## Mattel Intellivision

`intv-ntsc` runs a synthetic 1,024-word cartridge and Executive/GROM stub on the
stock NTSC Master Component (CP1610 + STIC AY-3-8900 + AY-3-8914). `intv-pal`
runs the same program on the PAL Master Component (4 MHz crystal, 312 lines × 64
cycles). `intv-ecs-ntsc` attaches the Entertainment Computer System (second
AY-3-8917 PSG at `$00F0..=$00FF` and 2 KiB RAM at `$4000..=$47FF`). None of the
three workloads needs retail firmware, GROM, ECS ROM or external media.

All three workloads populate all 240 BACKTAB cells (`$0200..=$02EF`) in Colour
Stack mode with alternating GROM and custom GRAM cards, animate all eight
moving objects (`$0000..=$0017`, mixing GROM/GRAM cards, double width/height,
flips and behind-background priority) with active MOB-to-MOB and
MOB-to-background collisions (`$0018..=$001F`), sweep horizontal delay
(`$0030`) and BACKTAB cell 0 every vertical blank, drive all three tone
channels on the main PSG (plus all three channels on the ECS PSG and ECS RAM
writes at `$4040` on `intv-ecs-ntsc`), and continuously poll both controller
ports in the main loop.

```sh
taskset -c 3 target/release/top-bench intv-ntsc --warmup 120 --fields 600 --json intv-ntsc.json
taskset -c 3 target/release/top-bench intv-ntsc --warmup 120 --fields 600 --compare intv-ntsc.json --json intv-ntsc-repeat.json
taskset -c 3 target/release/top-bench intv-pal --warmup 120 --fields 600 --json intv-pal.json
taskset -c 3 target/release/top-bench intv-pal --warmup 120 --fields 600 --compare intv-pal.json --json intv-pal-repeat.json
taskset -c 3 target/release/top-bench intv-ecs-ntsc --warmup 120 --fields 600 --json intv-ecs-ntsc.json
taskset -c 3 target/release/top-bench intv-ecs-ntsc --warmup 120 --fields 600 --compare intv-ecs-ntsc.json --json intv-ecs-ntsc-repeat.json
```

Each Exact row measures one pass through `IntvSession` with 189 × 240 software
video, 48 kHz stereo PCM and field digests. Warm-up absorbs the initial short
power-on field (24 lines before the first boundary). Nominal field budgets are
16.688 ms (`intv-ntsc` and `intv-ecs-ntsc`: 2,688,120 ticks/field at
161,079,525 Hz; 1,612,872,000 ticks or 10.013 emulated seconds over 600 fields)
and 19.968 ms (`intv-pal`: 319,488 ticks/field at 16,000,000 Hz; 191,692,800
ticks or 11.981 emulated seconds over 600 fields). The report records the
synthetic Executive stub in `firmware_sha1`, counts elapsed ticks as work, and
hashes the machine at the last measured cut, outside the timed interval.

Divide the nominal field budget (16.688 ms or 19.968 ms) by `plain_ms_per_field`
for the multiple of real time. Divide the row's `host_instructions` by `fields`
for instructions per field. Use a separate baseline for each workload.
`--wall-only` skips the hardware counters that `--compare` needs.

### I5 results and Play decision

On 2026-12-27 Shiki ran the commands above in sequence on logical CPU 3 of an
Intel N100, with Linux 7.3.10-6-omarchy x86-64 and rustc 1.98.1. The locked
release build used commit `93da7ee49` (synthetic cartridge SHA-1
`4b4f661379bc2968d3214d8a843e4bb646e5b394`, Executive stub SHA-1
`ab940e6b55840372059011ab5d2881d6596f8c82`). Each 600-field window covered
1,612,872,000 ticks (10.013 emulated seconds) on `intv-ntsc` and
`intv-ecs-ntsc`, and 191,692,800 ticks (11.981 emulated seconds) on `intv-pal`.

| Workload | Run | ms/field | × real time | Host instructions/field | Host instr/emu s |
| --- | --- | ---: | ---: | ---: | ---: |
| `intv-ntsc` | Baseline | 0.9681 | 17.24 | 9,863,925 | 591,073,430 |
| `intv-ntsc` | Repeat | 0.9711 | 17.18 | 9,863,923 | 591,073,315 |
| `intv-pal` | Baseline | 1.2251 | 16.30 | 12,487,151 | 625,358,120 |
| `intv-pal` | Repeat | 1.2186 | 16.39 | 12,487,151 | 625,358,120 |
| `intv-ecs-ntsc` | Baseline | 1.1779 | 14.17 | 12,533,237 | 751,025,927 |
| `intv-ecs-ntsc` | Repeat | 1.1780 | 14.17 | 12,533,239 | 751,026,054 |

All three repeats passed `--compare` at the default 3% threshold and matched
their baseline's final state hash: `a7e98ccca857ed0f` (`12099356684533099791`)
on `intv-ntsc`, `cc6466decd9075ba` (`14728009788525934010`) on `intv-pal`, and
`76ffe2c8de51c3f3` (`8574821567887950835`) on `intv-ecs-ntsc`.

**Keep Exact as the only profile (confirms plan D12).** Even the heaviest
workload (`intv-ecs-ntsc`, 1.1780 ms/field) used only 7.1% of its 16.688 ms
field budget (14.17× real time); stock NTSC used 5.8% (17.24× real time) and
PAL used 6.1% of its 19.968 ms budget (16.30× real time). These headless scenes
leave ample margin for desktop presentation and audio pacing and give no reason
to add a Play fast path.

## Sony PlayStation

`psx` runs a synthetic 512 KiB firmware image on an NTSC PU-18 PlayStation
(`MainBoard::Pu18`, `ConsoleRegion::NorthAmerica`, GPU-2). It requires no
retail BIOS, disc image or memory card image.

The reset stub (`0xBFC0_0000`) initializes the nine memory-control registers
and RAM size (`0x0B88`), enables coprocessor 2 (`SR.CU2`), copies the main
program into Main RAM (`0x8001_0000`), enables the 4 KiB instruction cache
(`0xFFFE_0130 = 0x0001_E988`), and drives all major subsystems simultaneously:

- **R3000A cached interpreter:** runs continuously from cached `KSEG0` Main
  RAM without halting, executing 16-word ALU, rotate and `MULTU` work slices
  across a 4 KiB Main RAM buffer paired with the zero-wait scratchpad
  (`0x9F80_0000`) between vertical blank edges (`I_STAT` bit 0).
- **GTE (`COP2`):** transforms 16 3D triangles per field via `RTPT`, `NCLIP`,
  `AVSZ3` and `NCDT` with per-field `TRX` oscillation (`-16..+15`), writing
  screen coordinates directly into a Main RAM `DMA` channel 2 linked list.
- **GPU rasterizer and blending:** 320 × 240 progressive NTSC scanout (263
  lines/field) with dithering enabled. Each field executes a 19-node `DMA`
  channel 2 linked list clearing VRAM (`GP0(02h)`), drawing eight opaque
  Gouraud-shaded triangles (`GP0(30h)`), eight overlapping textured
  Gouraud-modulated semi-transparent triangles (`GP0(36h)`, 4-bit `CLUT`,
  50/50 average blend), and two 16 × 16 raw textured sprites (opaque `GP0(7Dh)`
  and semi-transparent `GP0(7Fh)`).
- **SPU audio and reverb:** plays a looping 16-byte PS-ADPCM square-wave
  block across four stereo-panned voices routed through the 39-tap reverb
  filter with sustained ADSR envelopes and per-field pitch modulation on voice
  0, resampled from 44.1 kHz to 48 kHz stereo PCM.

```sh
taskset -c 3 target/release/top-bench psx --warmup 120 --fields 600 --json psx.json
taskset -c 3 target/release/top-bench psx --warmup 120 --fields 600 --compare psx.json --json psx-repeat.json
```

Each Exact row measures one pass through `PsxSession` with 320 × 240 software
video, 48 kHz stereo PCM (~802 frames/field) and canonical `VID2`/`AUD1`
digests. Each progressive NTSC field spans 263 lines, or 8,845,636,800 ticks
at 529,200,000,000 Hz (nominal 16.715 ms/field, 59.826 Hz; 600 fields =
~5,307,382,080,000 ticks or 10.029 emulated seconds). Field cuts land at the
end of the instruction or DMA stop part that crosses the field boundary, so
`instructions_per_second` normalizes by actual elapsed ticks. The report
records the synthetic firmware SHA-1 in both `sha1` and `firmware_sha1`,
counts elapsed ticks as work and hashes the machine at the last measured cut,
outside the timed interval.

Divide the nominal field budget (16.715 ms) by `plain_ms_per_field` for the
multiple of real time. Divide the row's `host_instructions` by `fields` for
instructions per field. `--wall-only` skips the hardware counters that
`--compare` needs.

### Q1 results, hot paths and Play decision

On 2026-12-28 Shiki ran the commands above in sequence on logical CPU 3 of
an Intel N100, with Linux 7.3.10-6-omarchy x86-64 and rustc 1.98.1. The
locked release build used commit `ddefeac16` (synthetic firmware SHA-1
`b1df0014f09a6a8af335fa85514ddc7c869c55cd`). Each 600-field measured window
covered 5,307,382,080,000 ticks (10.029 emulated seconds at 529,200,000,000 Hz,
nominal field budget 16.715 ms).

| Workload | Run | ms/field | × real time | Host instructions/field | Host instr/emu s |
| --- | --- | ---: | ---: | ---: | ---: |
| `psx` | Baseline | 45.5827 | 0.37 | 534,072,142 | 31,951,456,300 |
| `psx` | Repeat | 44.9561 | 0.37 | 534,072,140 | 31,951,456,172 |

The repeat passed `--compare` at the default 3% threshold (`-0.0000004%`
instruction delta, −128 host instr/emu s) and matched the baseline's final
state hash, `bec1b44cbf8377eb` (`13745465779435042795`).

#### Named hot paths

`perf` is not installed on Shiki (user-space `perf_event_open` counted retired
instructions directly), so attribution below pairs the measured **943.4 host
instructions per emulated system clock** (`31.95B / 33.8688 MHz`) with static
call-frequency analysis of the Exact step loop:

1. **Per-instruction device stepping and scheduler overhead (`Q4` / `Q2`):**
   Every single R3000A instruction (`crates/top-machine-psx/src/run.rs:95-115`,
   `machine.rs:303-317`) calls `Board::finish` → `Board::run` → `Board::round`
   (`board.rs:517-663`), `Board::finish_sound` (`output.rs:50-58`),
   `Board::serve_transfer` (`transfer.rs:47-105`), and `Machine::deliver`
   (`output.rs:155-166`). Inside every 1–6 clock instruction, `Board::run` and
   `Board::round` execute 64-bit divisions (`beam.left().div_ceil(tick)` and
   `Beam::count_dots` at `beam.rs:297`), query device wait functions, advance
   all three timers, step the CD drive, controller/front sockets, serial link,
   MDEC and GPU, synchronize six interrupt lines (`board.rs:677-688`), and
   arbitrate all seven DMA channels. Running devices on a catch-up schedule
   (`Q4`) inside block-timed CPU slices (`Q2`, KG3) is the highest-leverage
   reduction.
2. **Per-instruction R3000A fetch/decode and bus translation (`Q2`):**
   `top-r3000::Cpu::step` (`crates/top-r3000/src/cpu.rs:334-396`) performs
   I-cache tag lookup, full opcode decode, interrupt check, load-delay
   retirement and mul/div settle per instruction, while RAM/scratchpad loads
   and stores go through `Board::locate` (`board.rs:719-735,989-1045`) and
   `MemBlock::write` dirty-page tracking.
3. **Software GPU rasterizer, texture cache and blending (`V12` / Play):**
   `top-psx-gpu` dispatches texture cache lookup (`cache.rs:67-99`),
   modulation, dithering, blending (`pixel.rs:101-178`) and `VideoMemory`
   `MemBlock::write` per pixel (`raster.rs:103-135`). While modest in this
   320 × 240 16-triangle scene (~103k pixels/field), overdraw-heavy and
   640 × 480 interlaced titles scale linearly with pixel count.
4. **SPU 24-voice mixer and 39-tap reverb at 44.1 kHz (`Q4`):**
   `Spu::step` (`crates/top-psx-spu/src/spu.rs:348-475`) steps all 24 voices
   unconditionally (`voice.rs:220-258`) including silent idle voices, runs
   39-tap downsampling/upsampling reverb filters (`reverb.rs:110-217`) and
   writes four capture rings plus reverb taps through `MemBlock::write` every
   768 system clocks, followed by 44.1 → 48 kHz resampling (`output.rs:50-65`).
5. **Per-line video read-out and session presentation:**
   `Picture::read` (`output.rs:104-152`) and `Screen::show`
   (`crates/top-session/src/psx/present.rs:112-160`) stream all 76,800 active
   dots per field through `FieldWriter`, `VID2`/`AUD1` digests, and `CellGrid`.
   Minor relative to hot path 1 today, but a real floor once `Q2` + `Q4` cut
   CPU and device overhead.

**Build the Play profile (`Q2` + `Q4` + `Q3`), keeping Exact as the reference
oracle.** Even headlessly at 320 × 240 with zero CD-ROM DMA or desktop
presentation overhead, Exact used **269.0%–272.7%** of the 16.715 ms field
budget on Intel N100 (**0.37× real time**). `Q4` (device catch-up scheduling),
`Q2` (block-timed CPU engine under KG3), and `Q3` (Play profile verified
against Exact) are mandatory to reach full speed on efficiency-class hosts,
followed by `V12` (deterministic rasterizer worker threads under KG2) for
heavier GPU scenes. All fast paths follow `docs/process/FAST-PATHS.md`; Exact
remains the reference engine and the required profile for Hardcore, Ranked,
and Verify integrity claims.

## Neo Geo Pocket

`top-bench ngpc` and `top-bench ngp` run the synthetic Pocket fixture on the Color and monochrome boards (ADR-0019). They go through `NgpSession::run_frame` with video and PCM delivery, as the desktop does, and use the same protocol, report layout, `--json`, `--compare` and `--threshold` as the Mega Drive rows. Two things differ. Each pass boots a fresh machine and warms it up, instead of restoring a saved slot, so the plain, instruction-counted and timed passes cover the same interval. The field is the Pocket's: the cut at each entry into line 152, 199 lines of 1,030 ticks at the 12.288 MHz board grid. The report's `vdp_columns` is `0` and `firmware_sha1` is the SHA-1 of the synthetic BIOS image.

```sh
cargo build --locked --release -p top-bench
taskset -c 5 target/release/top-bench ngpc --fields 60 --json ngpc.json
taskset -c 5 target/release/top-bench ngpc --fields 60 --compare ngpc.json --threshold 3
taskset -c 5 target/release/top-bench ngp --fields 60 --json ngp.json
```

### Fixture

The images are built in `tools/top-bench/src/ngp.rs` from project-authored bytes on the test-only boot contract (`firmware/ngp-testboot/README.md`). No ROM, BIOS or dump is read or stored. The main program sets the stack, turns the watchdog off, copies an 11-byte Z80 program into the shared RAM and opens the sound gate. It then selects the PSG, loads one tile, eight map entries, one sprite and three palette words (the palette words take effect on the Color board only), and loops over audio, scroll and work-RAM stores padded with no-operations. The Z80 counts up through both PSG ports. Both CPUs, the K2GE, the T6W28 and the mixer run in every field. Interrupts stay masked and no micro-DMA channel is programmed, so the MCU row measures the timers, serial ports, ADC and watchdog only. The fixture does not stand for a retail game: it fixes a workload that repeats to the instruction, so a change in a row is a change in the code. Private cartridges with the stock BIOS are not wired into this tool yet.

### Rows

| Stage | Deterministic work per measured window | Scope |
|---|---|---|
| TLCS-900/H | Transitions that retire an instruction (an instruction that completes through an interrupt entry, standby or block-repeat element is not counted) | CPU transitions and the main-bus accesses they make, including K2GE and cartridge accesses |
| Z80 | Instructions retired | Sound CPU and its shared-RAM arbitration |
| K2GE rendering | Lines drawn | Line render and sprite snapshot at the raster events |
| T6W28 / DACs | Native visits (192 kHz) | PSG step and source observation, from visits and from write catch-up |
| Pocket mixer | Stereo pairs emitted (48 kHz) | Scaling, rounding and delivery of each pair |
| MCU peripherals (timers, DMA) | Device updates | Timer, serial, ADC and watchdog catch-up, and every micro-DMA transition |
| Scheduler / bus | — | Deadline selection, receipts, RTC, flash, input events and remaining board work |
| Presentation | — | Digests and picture conversion in the session |

Visits and pairs that a PSG write completes before it applies are charged to the T6W28 and mixer rows, not to the CPU that made the write. A K2GE register write that renders part of a line charges its CPU row.

### Recording the budget

1. Build once in release mode (`cargo build --locked --release -p top-bench`) on the designated profiling host. Pin with `taskset -c 5`.
2. Run `top-bench ngpc --fields 60 --json ngpc.json` five times. Rows that need hardware counts must show a number, not `unavailable`. Keep the runs whose `state` and `ticks` agree.
3. Take the largest `instructions_per_second` of each row across the runs. Set that row's `budget` in the baseline to that value times `1 + threshold / 100`, rounded up to three significant digits. Do the same for `plain_instructions_per_second` and record the total beside it.
4. Judge the total against the slowest host the project supports: it must leave the TLCS-900/H row a minority of that host's instruction rate with room for video and audio delivery. If it does not, open a performance issue. Do not raise the budget to make the gate pass.
5. Record the table below and the commit it was measured at in the Neo Geo Pocket performance issue (#344). Keep `ngpc.json` and `ngp.json` with the other baselines, outside git.
6. Check each later change with `--compare` against the same baseline. A row that grows more than the threshold, or passes its budget, fails the command and names the row.

Measured at `fe49d032` merged with `main` (2026-12-18), release build, one pinned logical CPU (`taskset -c 5`), five runs per workload with identical final state and ticks, 60 fields after 120 warm-up. Each cell is the largest of the five runs, then the recorded `budget` (that value plus 3%, rounded up to three significant digits). Stage rows come from the instrumented pass and can sum to more than Plain Play. Plain Play is about 4.7–4.9 ms per field on this host. The TLCS-900/H row is about 15% of the total; the scheduler and bus row is about 70% and is the first place to look for speed.

| Row | `ngpc` host instr/emulated s (max of 5 · budget) | `ngp` host instr/emulated s (max of 5 · budget) |
|---|---|---|
| Plain Play | 2,932,335,924 · 3,030,000,000 | 2,905,330,853 · 3,000,000,000 |
| TLCS-900/H | 447,724,079 · 462,000,000 | 447,724,158 · 462,000,000 |
| Z80 | 880,436,025 · 907,000,000 | 880,436,075 · 907,000,000 |
| K2GE rendering | 388,675,933 · 401,000,000 | 366,044,958 · 378,000,000 |
| T6W28 / DACs | 34,771,878 · 35,900,000 | 34,771,880 · 35,900,000 |
| Pocket mixer | 7,511,674 · 7,740,000 | 7,511,673 · 7,740,000 |
| MCU peripherals | 426,244,088 · 440,000,000 | 426,244,099 · 440,000,000 |
| Scheduler / bus | 2,051,692,565 · 2,120,000,000 | 2,051,692,754 · 2,120,000,000 |
| Presentation | 57,046,128 · 58,800,000 | 52,671,980 · 54,300,000 |

The orchestrator fills this table from the first gate run; the cell values come from the JSON reports, never from the wall-clock rows.

### Performance panel

The desktop panel lists the Pocket's rows with the names above: `TLCS-900/H`, `Z80`, `K2GE rendering`, `T6W28 / DACs`, `Pocket mixer` and `MCU peripherals (timers, DMA)`. `Console (scheduler, RTC, flash)` is the remaining time of the scheduler and `Presentation` is shown as frame overhead. The desktop session forwards the panel's hooks to `NgpSession::set_profiling`. Run-ahead predictions are not profiled, so a session with run-ahead enabled shows the retained field only. `private_pocket_performance_panel` in `apps/top-app/src/desktop/performance_tests.rs` captures the panel when `TOP_NGP_PERF_ROM`, `TOP_NGP_PERF_BIOS` (the stock BIOS folder) and optionally `TOP_UI_DUMP` are set; it skips otherwise.

## 3DO

`top-bench tdo-cel` and `top-bench tdo-dspp` run synthetic firmware on the
stock FZ-1 USA configuration. Both use the native 3DO Play path with timed
CLIO video and PCM delivery. They require no stock BIOS or disc.

- `tdo-cel` repeatedly draws a 320 × 128 unpacked 16-bit CEL. Its 50/50 PIXC
  blend exercises framebuffer reads, pixel math and writes while CLIO scans
  the bitmap through the VDLP. The guest polls MADAM and counts completed
  lists. The benchmark checks that drawing completes and changes VRAM. The
  guest fills the source texture during warm-up, so use at least 30 warm-up
  fields for timing runs.
- `tdo-dspp` uploads a program through CLIO MMIO. The program performs 96
  multiply and store operations per DSPP reload, queues a stereo sample and
  sleeps until the next reload. CLIO outputs audio at 44.1 kHz while the ARM
  runs a branch loop. The benchmark checks that the output PCM is active.

```sh
cargo build --locked --release -p top-bench --bin top-bench
target/release/top-bench tdo-cel --fields 120 --wall-only --json cel.json
target/release/top-bench tdo-dspp --fields 120 --wall-only --json dspp.json
```

The measured interval excludes firmware generation, boot, warm-up and the
final state hash. The console reports total elapsed seconds, milliseconds per
field and effective fields per second. The JSON uses the standard report
layout with a single `3do-field` row for the full Play interval. With PMU
collection enabled, `--compare` checks the compatible final state and the
instruction budget for that row. For repeated wall-only runs, compare the
`state` and `ticks` values before comparing timings.

## Atari Jaguar

The Jaguar workloads boot project-authored console ROM bytes through the real
reset path of a bare NTSC cartridge board. No console, CD or wave ROM is read.
The 68000 writes the GPU and DSP loops into their SRAM and starts them.

| Workload | Guest work | Status |
|---|---|---|
| `jag-arbiter` | 68000 DRAM loop against a GPU SRAM loop that stores to and loads from DRAM every iteration, with refresh on | Runs |
| `jag-gpu-sram` | GPU ALU and local SRAM loop with one DRAM store per 256 iterations, 68000 stopped | Runs |
| `jag-fifo` | Jerry audio: DSP loop that reads DRAM and writes both serial transmit registers on the internal serial clock, 68000 stopped | Runs |
| `jag-op` | Object Processor draws a 320 by 240 16-bit bitmap; the 68000 restores the header it consumes | Runs |
| `jag-blitter` | Blitter copies 64 lines of 320 16-bit pixels in phrase mode, relaunched by the 68000 | Runs |

```sh
cargo build --locked --release -p top-bench --bin top-bench
target/release/top-bench jag-arbiter --json arbiter.json
target/release/top-bench jag-arbiter --compare arbiter.json --threshold 3
target/release/top-bench jag-gpu-sram --json gpu.json
```

A field here is a fixed 1001/60000 s of emulated time, not a video field. The
default protocol is 120 warm-up fields and 6 measured fields.

Each report names what was measured:

- `release_build` and `target`: the build. Only release reports are baselines.
- `reference_host_class`: the host class that owns the thresholds.
- `ticks`, `hz` and `emulated_seconds`: the emulated duration.
- `max_instructions_per_second`: the throughput threshold.
- `state`: the final state hash compared by `--compare`; `pinned_state` is the
  value checked into the source.
- `stages.jag-play`: ordinary Play only.
- `stop_save_ms`: mean host time of one state `save`, state `load` and
  state-`file` save.
- `bus`: per-master transfers, busy ticks and wait ticks, from a second run of
  the same interval with the `BusOccupancy` observer. That run must end in the
  same state as Play. Plain Play uses a disabled observer and counts nothing.

`reference_host_class`, `pinned_state` and `max_instructions_per_second` read
`to pin` until a release run on the chosen host supplies them. They are set in
`tools/top-bench/src/jag.rs` and are checked only under the default protocol.

### Adding a workload

Add the variant, its name in `Workload::parse`, its guest code in `console` and
its arm in `Workload::program`: the DRAM longwords the guest must keep changing,
with unpinned `Pins`.

### Pinned gameplay and CD scenes

These are not wired yet. A gameplay or CD scene needs user-supplied firmware and
media, so it is named by hash and read from a private directory, never
committed. It adds a `Workload` variant that loads them with `Firmware::resolve`,
reaches the scene from a fixed input recording, and pins the final state, video
and audio digests, the duration and the threshold in the same way as the
synthetic set. A CD scene also names the disc hash and the drive speed.

## Dreamcast

`dc-windows` measures the seven retail windows of
[the Dreamcast measurements](../research/dc/performance.md), which describe its
media and commands. `--engine accurate`, `--engine blocks` and `--engine native`
choose what runs. The exit code is a failure when two engines differ, when a
digest is not the one of the page, or when the host refused host code that was
asked for or lost it in the middle of a run. The tool prints the reason and still
compares the other engines. Its state files hold guest memory and stay outside
git.
