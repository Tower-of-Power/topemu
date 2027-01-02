<!-- SPDX-License-Identifier: MPL-2.0 -->
# Dreamcast Play cost per field, 2026-12-28 to 2026-12-29

The baseline is `09970023494cbf14bab80be0ca97c5ffa7237a48`. These measurements
use the shared interpreter in the Dreamcast machine. Play still runs the
reference schedule. The host clock and sampler live in a headless caller.
Across the seven windows, the five changes together removed 35.5–47.7%
of retired instructions. The first match still took 27.9 seconds of CPU
time per emulated second on this machine.

Balanced now runs games through the SH-4 block engine and the direct-RAM
path (#5196). The per-window tables below predate that change. The same
windows with the block engine and with its blocks as host code are in
[Block engine](#block-engine-2027-01-01). Host code is off in a launch
(ADR-0095 §7).

## Repeating the run

`dc-windows` in `tools/top-bench` runs the seven windows under the conditions
below, with the reference loop, with cached blocks and with blocks as host
code. It compares the digests with the table of this page and the three end
states with each other, counts instructions, and prints the counters of the
block engine and of its host code, with the reason when the host has none. The
instructions in blocks, the single steps and the idle loops that were skipped
are three separate counts. It has no sampler, and it opens the disc
with the reader of the desktop. The figures of this page come from an earlier
program with the same conditions.

```sh
cargo build --release -p top-bench --bin dc-windows
dc-windows --boot BOOT --disc DISC --save-states DIR     # once: the reference loop
dc-windows --boot BOOT --disc DISC --states DIR          # the cost of each engine
dc-windows --boot BOOT --disc DISC --states DIR --cut    # a restore and a rewind in each window
```

The first command runs more than 3,600 fields in the reference loop. To split
it, name one window at a time in the order of the table, such as
`--window arcade`: it goes on from the latest earlier state in the folder.

- Use the x86-64 release profile (fat LTO, one codegen unit, Rust 1.98.1).
  This run used a Ryzen 5 PRO 4650GE under concurrent build load.
- Power on `Dc` with the North American retail profile, composite cable,
  generated flash, `CivilTime::new(1_000_000_000)`, zero-filled RAM with
  seed zero and an idle pad in port 0. No VMU. Boot ROM SHA-1
  `8951d1bb219ab2ff8583033d2119c899cc81f18c`. For the disc run use CHD
  SHA-1 `991ba4a4b7eebdca178833e6daf380a23c67e28b`, converted to an
  uncompressed CHD and opened with `top_disc::open_chd` before timing.
- For each field, call `run_dc_with_output` with `Play`, serial tile jobs,
  a reusable recovery slot and a sink collecting all pixel codes and PCM.
  Use `dc_field_candidate` until `dc_fields_completed` changes. The first
  completed field is 1. On disc, at completed-field counts 960, 1008, …
  2208 hold Start for six fields each. At 2256, 2304, … 3360 do the same
  with A. Otherwise leave the controller idle.
- Measure only the run calls. Count retired user instructions on the
  calling thread with `perf_event_open` and sample its instruction pointer
  with `SIGPROF` from `ITIMER_PROF` at 1 ms. Resolve executable offsets
  with `nm -SC`.
  CPU milliseconds use the thread clock. Frequency and sibling load changed
  between runs, so use instruction counts for comparing builds. Counts
  include the signal handler and sink. The shared host makes small
  differences in CPU time inconclusive.
- Start each later window from a state saved by the baseline immediately
  before its first field. Compare SHA-256 per field over the concatenated
  little-endian 32-bit pixel codes and separately over interleaved
  little-endian stereo i16 samples. Compare the cut increments, pixel
  lengths and kernel state hashes at window ends as well. This tests
  continuation from the same cuts. Only the first window starts at power on
  in every build.

The last two windows follow Arcade selection and the static loading
picture. The later one has a time display and a second-player prompt.
“Stage 1” identifies the first match by that sequence. The stage number
was not independently legible. The timings apply to these particular
fields, including the opening of the match.

All five changes matched all 330 fields and the seven end states. To
check a window, concatenate its raw 32-byte field digests in order, then
take SHA-256 again. The first 16 hexadecimal digits are below.

The table holds the values of 2027-01-01, from main at `71125a425`. The drive
timing of #5071 came after the measurements of this page and moved what the
game does from the first load on, so the digests from the Arcade menu on
changed. The program of this page gives the old sound of the Arcade menu
(`d1f586ce77086e5b`) at the parent of #5071 and the new one at #5071. The
last three windows were not run at those two commits. In every window the
reference loop itself gives the values below.

| Phase | Video | Stereo PCM |
|---|---|---|
| Boot | `5193ab9f548cc70a` | `f5bb1bbc134da1dd` |
| ROM menu | `ae281805c697305d` | `9884ac5d93f3872e` |
| Disc boot | `89a1590959438908` | `fb076f7e6d9740c9` |
| Arcade menu | `ec0f13400c6ca2f2` | `ec2923b146bafd78` |
| Selection | `db81459707ee7af4` | `3c5036e0d487ea76` |
| After loading | `093ba1867a4f08ab` | `544d2a45d0a9c4cc` |
| Stage 1 | `161863d74e30cde2` | `9469bae0d27e238e` |

## Retired instructions

Millions per field, mean over the indicated range, cumulative from left to
right. Each column adds one change to the preceding build. The order here
is the local measurement order, independent of merge order. No clock,
state layout or behaviour epoch changed.

| Phase and fields | Baseline | INTC | Replay | Deadline | Map | Dispatch |
|---|---:|---:|---:|---:|---:|---:|
| Boot without disc 1–60 | 3873 | 3069 | 2607 | 2489 | 2242 | 2026 |
| ROM menu 421–450 | 5350 | 4494 | 3930 | 3795 | 3512 | 3203 |
| Disc boot 241–300 | 4558 | 3754 | 3193 | 3061 | 2777 | 2462 |
| Arcade menu 1351–1380 | 5208 | 4411 | 3883 | 3752 | 3468 | 3156 |
| Selection 2251–2280 | 5788 | 4984 | 4458 | 4326 | 4043 | 3733 |
| After loading 3361–3420 | 5279 | 4457 | 3933 | 3801 | 3519 | 3217 |
| Stage 1 3601–3660 | 5845 | 5007 | 4483 | 4351 | 4070 | 3771 |

1. INTC (#5020) checks the pins, then visits priority groups by reference only
   when a module requests service. The old loop copied 352 bytes per poll on
   x86-64.
2. Replay (#5022) defers exception entry until it can distinguish a
   suspension from a fault. It can then undo the clocks, PR and SR/bank
   selection on suspension without copying the entire CPU in and out.
3. The processor tests the inclusive event deadline (#5023) before calling
   `events_to`. Its prologue probed three stack pages even between events.
4. Address decode (#5024) handles main RAM and boot ROM before folding device
   images. The normal ROM gate during drive DMA still applies.
5. The existing instruction flags select memory and branch handlers
   directly after legality, privilege, FPU and timing checks.

### Dispatch by itself

With only dispatch applied to `44ae16575`, boot fields 1–60 went from
3,873.43 to 3,657.74 million instructions per field (5.57% fewer). This
comparison used the same no-disc power-on, serial Play and release profile
with a simpler output sink and `perf_event_open` without the sampler. Both
builds matched the video and PCM hashes above and ended at kernel state
hash `12646881147007260598`. In the cumulative run the same change saved
about 216 million instructions on a smaller base of 2,242 million (9.6%).

The dispatch comparison can also run without media. It covers every word
alone and in a delay slot, with both values of SR.MD, SR.FD, FPSCR.PR and
FPSCR.SZ. It checks the next action or fault, CPU state including issue
clocks, and the sequence of operand accesses against the previous dispatch.

```sh
top-cargo test --release -p top-sh7750 --lib dispatch_tests -- --ignored
```

## Baseline samples

Percent of samples by containing symbol, rounded. The SH-4 column counts
interpreter symbols. `Machine::part` includes inlined chip work, interrupt
arbitration and scheduling. The loop includes event dispatch and device work
inlined there. The bus column includes board decode, memory accesses and
address translation. PVR includes texture work, shown separately in
parentheses. Audio combines ARM, AICA and resampling symbols. Almost all
audio samples are in the ARM and sound bus symbols. Inlining puts some
mixer work in the event loop, so these are lower bounds on device cost.
GD-ROM symbols were below 0.1% even over fields 961–1020 after dismissing
the memory-card prompt. Disc import and decompression are outside the measurement.

| Phase | Samples | SH-4 | Part | Loop | Bus | PVR (texture) | Audio | Outside executable |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Boot | 28013 | 24.5 | 20.6 | 13.7 | 13.1 | 0.6 (0.1) | 2.0 | 25.3 |
| ROM menu | 21170 | 22.9 | 17.3 | 10.7 | 11.2 | 14.8 (2.8) | 1.9 | 21.2 |
| Disc boot | 25986 | 26.6 | 19.0 | 13.2 | 12.3 | 4.4 (0.2) | 1.8 | 22.5 |
| Arcade menu | 16125 | 23.1 | 16.9 | 11.6 | 12.7 | 13.1 (5.2) | 2.1 | 20.3 |
| Selection | 15337 | 21.2 | 15.1 | 11.1 | 10.7 | 21.7 (7.5) | 1.7 | 18.4 |
| After loading | 29450 | 23.7 | 16.4 | 11.8 | 11.8 | 14.9 (4.6) | 1.8 | 19.6 |
| Stage 1 | 39727 | 21.9 | 15.8 | 9.9 | 11.4 | 20.4 (5.9) | 1.8 | 18.4 |

The dominant addresses outside the executable land in the libc copy loop.
That share fell to 0.4% on boot and 1.9% in the ROM menu. On selection the
final build spent 32.2% in the renderer. Pixel shading took 12.9%, stored
texel lookup 8.2%, texture decode 2.9% and the tile draw loop 4.6%.
In the first match, the renderer took 30.5% in total, including 10.7%
in pixel shading, 7.1% in stored texel lookup, 1.7% in texture decode and
6.7% in the tile draw loop. SH-4 symbols and `Machine::part` together
still took 43.5%, plus 12.7% for bus and memory and 8.4% for the run loop.
ARM and sound bus symbols took 2.6% and other audio symbols took 0.08%.

No sampling evidence here justifies changing the ARM interleave or GD-ROM
timing. Translation already uses direct addresses for P1/P2 and skips TLB
lookup with translation off. Operand-cache RAM still needs its own check.

## Code size

The probe's `.text` went from 1,024,606 to 1,025,198 bytes. `Machine::part`
went from 6,160 to 7,067 bytes. The ordinary replay instance of `Cpu::execute`
and `execute_memory` together went from 5,229 bytes to 4,874 after inlining.
The single `Canvas::draw` stayed at 15,642 bytes.

For [ADR-0068 W2](../../adr/0068-rendering-numbers-threads-and-gpu.md), a separate `nm -SC --size-sort`
of the installed x86-64 desktop binary (ELF build ID
`b7f7d09af40fbad3fe617141ad55553a7da472b0`) found two Dreamcast `run::execute`
symbols, 1,255 and 1,391 bytes. Both use `WithWorkers<Play>`, one with the
stop predicate and one without. There is one 6,423-byte `Machine::part`,
one 15,642-byte `Canvas::draw` and no third plain-Play execution symbol.
This checks the shipped copy count independently of the serial probe.

## Remaining cost

These are CPU milliseconds per field, followed by CPU time divided by
emulated time. A ratio of 1 would mean that the calling thread used one
second of CPU per second emulated. This excludes presentation and worker
overhead.

| Phase | Baseline ms | Final ms | Baseline ratio | Final ratio | Fewer instructions |
|---|---:|---:|---:|---:|---:|
| Boot | 466.6 | 241.9 | 28.0 | 14.5 | 47.7% |
| ROM menu | 704.5 | 351.7 | 42.2 | 21.1 | 40.1% |
| Disc boot | 433.1 | 264.4 | 26.0 | 15.8 | 46.0% |
| Arcade menu | 536.9 | 292.7 | 32.2 | 17.5 | 39.4% |
| Selection | 511.1 | 399.7 | 30.6 | 24.0 | 35.5% |
| After loading | 490.9 | 327.3 | 29.4 | 19.6 | 39.1% |
| Stage 1 | 661.5 | 464.8 | 39.6 | 27.9 | 35.5% |

At the time of these figures the next cross-phase candidate was
[Foundation B (G1)](plan.md), which the next section measures, starting
with an explicit stop deadline and lockstep checks against this interpreter.
A block must respect interrupts, a cut inside an instruction, translation
changes and writes to code. On the graphics side, measure texture reuse
within each immutable tile job before adding a cache. The serial figures
alone cannot predict the benefit of adding workers.

## Block engine, 2027-01-01

Main at `71125a425`, run by `dc-windows --cut` from an executable of the
`headless.yml` workflow. That build has no link-time optimisation, so this
section gives ratios between engines of one executable and no speed. Do not
compare its figures with the tables above.

All three engines gave the same picture, sound and end state in all seven
windows, with a restore and a rewind in the middle of each. The table has the
retired host instructions per field divided by those of the reference loop.
The worst field is the most expensive one of each engine.

| Phase | Blocks | Blocks, worst field | Host code | Host code, worst field | SH-4 instructions as host code |
|---|---:|---:|---:|---:|---:|
| Boot | 0.84 | 1.23 | 0.88 | 1.26 | 33.7% |
| ROM menu | 0.78 | 0.78 | 0.80 | 0.85 | 7.3% |
| Disc boot | 0.72 | 0.72 | 0.74 | 0.79 | 1.0% |
| Arcade menu | 0.79 | 0.79 | 0.80 | 0.82 | 0.6% |
| Selection | 0.83 | 0.84 | 0.85 | 0.90 | 1.8% |
| After loading | 0.84 | 0.87 | 0.92 | 0.97 | 5.2% |
| Stage 1 | 0.86 | 0.92 | 0.93 | 0.97 | 7.3% |

Host code cost more than cached blocks in every window. About two thirds of
the blocks are refused, and the reason is below: it replaces a small part of
what a block costs. The idle-loop collapse never ran in any window.

### Where a block goes

An average block has four to six SH-4 instructions. It costs about 3,200 host
instructions in Boot. In Stage 1 the whole field comes to about 9,200 for
each block, with the renderer. The samples below are instruction addresses, one for
each million retired instructions in user space (`perf_event_open`): 132,698
in Boot and 287,005 in Stage 1. Each pair of columns has the share and the
host instructions for each block.

| Cached blocks | Boot | | Stage 1 | |
|---|---:|---:|---:|---:|
| Renderer and picture, with its array helpers | 2.5% | 79 | 49.2% | 4,511 |
| Memory instructions: bus, recorded effects, invalidation check | 22.1% | 704 | 13.3% | 1,218 |
| Block entry and scheduler | 16.2% | 517 | 5.6% | 512 |
| Dispatch, register and FPU instructions | 13.9% | 444 | 6.1% | 556 |
| Board loop: interrupts, horizon, next event | 11.7% | 375 | 3.0% | 271 |
| Lookup: key, page epochs, cache | 10.2% | 325 | 4.0% | 371 |
| Copies in libc | 8.5% | 272 | 5.1% | 468 |
| Sound | 6.5% | 208 | 3.7% | 337 |
| Idle-loop question | 1.4% | 43 | 0.5% | 47 |
| Removing evicted blocks | 0.0% | 1 | 4.3% | 392 |
| Other | 7.1% | 225 | 5.2% | 479 |

The work around a block (entry, board loop, lookup, copies, idle question) is
48% in Boot and 18% in Stage 1, about 1,500 to 1,700 host instructions each
time. Host code can replace at most the dispatch and register line, 13.9% in
Boot and 6.1% in Stage 1, and it adds its own entry.

The array helpers are small functions that this build does not inline. A
published build inlines more, so the renderer and the block engine can both
have other shares there.

### Next steps by measured cost

1. **Renderer.** Half of the instructions of a field in Stage 1, with serial
   tile jobs as in the rest of this page. Most of it is stored texel lookup,
   plane setup and pixel shading. Worker threads take it off the calling
   thread but do not reduce it. Its share with workers was not measured.
2. **Work around each block.** 48% in Boot, 18% in Stage 1. The runner goes
   back to the board loop after every block, makes a new bus view with a copy
   of the memory table, asks the interrupt controller, builds the key from the
   page epochs, copies the block out of the cache and copies the outcome.
   Running on to the next block inside one budget, until an event, a device
   access or an invalidation, should remove most of it.
3. **Memory instructions.** 22% in Boot, 13% in Stage 1. Every access builds a
   record of effects, also for plain RAM, where nearly all of it stays empty.
4. **Host code.** Worth measuring again after 2 and 3. Until then it stays off.

### Size of the block cache

Stage 1, cached blocks, `dc-windows --window stage1 --cache-blocks N` from the
state before it, 60 fields, an executable without link-time optimisation. All
four sizes gave the same picture, sound and end state.

| Blocks kept | Built per field | Evicted per field | Host instructions per field |
|---:|---:|---:|---:|
| 4,096 (before) | 5,166 | 5,098 | 4,761 M |
| 8,192 | 3,711 | 3,574 | 4,829 M |
| 16,384 (default) | 347 | 74 | 4,531 M |
| 32,768 | 328 | 0 | 4,521 M |

The window builds 19,660 blocks when none has to leave. With 8,192 most of them
still leave before their next use, and each removal cost more than with 4,096,
because it walked every block of the address space. Since this measurement a
removal looks up the one block, so its cost no longer grows with the cache.

Before and after, for all windows: `dc-windows --cut` of the same kind of
executable, at `71125a425` with 4,096 blocks (the table above) and at
`55b30a066` with 16,384 and the cheaper removal. Each figure is the host
instructions per field divided by those of the reference loop in the same run.
The three engines agreed in picture, sound and end state again.

| Phase | Blocks | Blocks, worst field | Host code | Host code, worst field |
|---|---:|---:|---:|---:|
| Boot | 0.84 → 0.83 | 1.23 → 1.22 | 0.88 → 0.87 | 1.26 → 1.25 |
| ROM menu | 0.78 → 0.77 | 0.78 → 0.77 | 0.80 → 0.79 | 0.85 → 0.84 |
| Disc boot | 0.72 → 0.71 | 0.72 → 0.71 | 0.74 → 0.73 | 0.79 → 0.78 |
| Arcade menu | 0.79 → 0.78 | 0.79 → 0.78 | 0.80 → 0.79 | 0.82 → 0.81 |
| Selection | 0.83 → 0.82 | 0.84 → 0.83 | 0.85 → 0.84 | 0.90 → 0.89 |
| After loading | 0.84 → 0.78 | 0.87 → 0.78 | 0.92 → 0.80 | 0.97 → 0.84 |
| Stage 1 | 0.86 → 0.81 | 0.92 → 0.89 | 0.93 → 0.83 | 0.97 → 0.90 |

The gain is in the two windows that lost blocks before. The change of about
0.01 in the others also has the work that reached main between the two builds.
In these runs only Stage 1 still evicts: 1,105 blocks in 80 fields.

## Media-free speed census (PERF-09 and PERF-10)

The `dc` workload measures one synthetic title. It runs one sixtieth of a
second on the machine clock grid and renders a frozen scene once per field.
It needs no BIOS, disc, saved state or graphics device. To reproduce the
fixed run with the session dependencies disabled, use

```sh
CARGO_BUILD_JOBS=2 cargo run --release -p top-bench --no-default-features --bin dc-field
```

The regular CLI runs the same code with configurable field counts and a
JSON destination. Both entry points leave CPU affinity unchanged so that
the renderer can use multiple cores.

```sh
CARGO_BUILD_JOBS=2 cargo run --release -p top-bench --bin top-bench -- dc \
    --warmup 2 --fields 12 --wall-only --json "$TMPDIR/dc.json"
```

### What each column measures

- **SH-4** covers 3,200,000 core clocks in a translated, register-only
  loop with a delayed branch. **Memory/SQ** covers the remaining 125,000
  clocks. This loop loads and stores main RAM and issues two translated
  32-byte store queues to RAM and the TA FIFO. The host selects the next
  loop only after completing a pending instruction. Both columns include
  scheduling and other board events, with sound time subtracted.
- **AICA** measures ARM execution and mixing inside the board's sample
  event. The ARM program sets master volume and branches to itself while
  a looping PCM voice plays. The block engine carries the last instruction's
  excess clocks into the next sample. Raw stereo samples are compared
  before resampling.
- **Tiles** includes rendering and RGBA8 readback. The Exact path uses
  `top_pvr2::frame::render` and the corpus VRAM copy and unpacking code.
  Play uses software Draw3d, including buffer allocation and worker startup
  and join. **Translation** covers scene conversion excluding **Atlas**,
  which measures texture binding, lookup and any required decoding.
  The scene has 300 tiles at 640×480 with raster, twiddled and mipmapped
  textures. The TA bursts are end-of-list packets. The renderer input is
  independent of that stream.
- **Total** sums elapsed host time for the two machine runs and one
  render. It includes instrumentation and submission overhead. State
  hashing, comparisons, machine creation and warm-up are outside the
  measurement. The 60 Hz target is 16.67 ms.

Cached Play uses the cached SH-4 interpreter with direct RAM, store queues
and code-page tracking, the model ARM, and one renderer worker. Native
Play uses the host JIT for the immutable translated loop, the cached
fast-memory engine for the RAM/SQ loop, and ARM Play with idle collapse.
Both paths keep the board's event and cut guards. The workload checks for
actual native block execution, skipped idle cycles, both burst routes,
RAM reads and writes, and bitmap skips before publishing a result.

For every field including warm-up, both cut hashes and raw stereo samples
must match Exact. The frozen 1× frame must match the model byte for byte.
The optional 2× row compares 1280×960 RGBA8 against serial 2× Play. The
enhancement has no Exact counterpart. These measurements describe the
synthetic workload only. The retail field windows above include different
instruction mixes, scene complexity and device traffic.

### Shiki results, 2026-12-29

Intel N100, four cores, x86-64 Linux, Rust 1.98.1, release with fat LTO
and one codegen unit. Each row is the arithmetic mean in host milliseconds
over 12 fields after two warm-up fields. The table uses the repeat run
after local builds and checks finished. Shiki is shared and the rows run
sequentially, so small timing differences are inconclusive. Speedup divides
the 1× Exact total by the row total, including for the 2× enhancement.
Exact has no separate translation or atlas stage.

| Mode | Workers | Scale | SH-4 | Memory/SQ | AICA | Tiles | Translation | Atlas | Total | Over 60 Hz budget | Speedup |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Exact | 1 | 1× | 151.87 | 14.64 | 9.49 | 23.94 | — | — | 199.95 | 183.28 | 1.00× |
| Cached | 1 | 1× | 44.21 | 17.65 | 9.80 | 42.34 | 0.149 | 0.022 | 114.17 | 97.51 | 1.75× |
| Native | 1 | 1× | 28.53 | 15.96 | 1.25 | 41.04 | 0.142 | 0.022 | 86.94 | 70.28 | 2.30× |
| Native | 2 | 1× | 28.05 | 16.01 | 1.21 | 21.02 | 0.143 | 0.021 | 66.46 | 49.79 | 3.01× |
| Native | 4 | 1× | 28.41 | 15.95 | 1.24 | 12.62 | 0.144 | 0.021 | 58.39 | 41.72 | 3.42× |
| Native | 4 | 2× | 28.75 | 16.10 | 1.25 | 53.57 | 0.148 | 0.022 | 99.83 | 83.17 | 2.00× |

At 1×, two and four workers cut native tile time by factors of 1.95 and
3.25 relative to one worker. Serial Draw3d cost more than the model on
this scene. Four workers brought tiles below 16.67 ms, but SH-4 alone
still took 28.41 ms. The full field missed the target by 41.72 ms.
Memory/SQ also cost more than Exact in every Play row. The next useful
measurements would separate scheduling from block dispatch and queue
delivery within those two phases.

Counters include the two warm-up fields. Each Play run recorded 4,197
atlas hits and three cold misses (99.93% hits), 1,876 bytes of resident
RGBA8 and 1,876 bytes in the separate 16 MiB backing cache. One upload
included four additional mip levels. No entries were evicted or invalidated
in this frozen scene. The dirty-range test changes two VRAM bytes after
32 hot frames and verifies a single texture is decoded again.

Each Play row issued 249,547 RAM bursts and 249,535 TA bursts and skipped
750,033 invalidation checks through the code-page bitmap. Each native row
executed 1,413,360 native blocks and skipped 5,247,384 ARM idle clocks.
Both runs matched at every cut and produced the same final state hash
`14839305755754466994` and counters. The 12-scene GPU-08 suite also
matched the model at one, two, three and four workers, including render
to texture. ARM64 was not measured on this host.
