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

1. Plain Play measures the total user instructions and elapsed host time with no stage hooks. Use this row for overall capacity.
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

| Row | `ngpc` host instr/emulated s | `ngp` host instr/emulated s |
|---|---|---|
| Plain Play | pending | pending |
| TLCS-900/H | pending | pending |
| Z80 | pending | pending |
| K2GE rendering | pending | pending |
| T6W28 / DACs | pending | pending |
| Pocket mixer | pending | pending |
| MCU peripherals | pending | pending |
| Scheduler / bus | pending | pending |
| Presentation | pending | pending |

The orchestrator fills this table from the first gate run; the cell values come from the JSON reports, never from the wall-clock rows.

### Performance panel

The desktop panel lists the Pocket's rows with the names above: `TLCS-900/H`, `Z80`, `K2GE rendering`, `T6W28 / DACs`, `Pocket mixer` and `MCU peripherals (timers, DMA)`. `Console (scheduler, RTC, flash)` is the remaining time of the scheduler and `Presentation` is shown as frame overhead. The desktop session forwards the panel's hooks to `NgpSession::set_profiling`. Run-ahead predictions are not profiled, so a session with run-ahead enabled shows the retained field only. `private_pocket_performance_panel` in `apps/top-app/src/desktop/performance_tests.rs` captures the panel when `TOP_NGP_PERF_ROM`, `TOP_NGP_PERF_BIOS` (the stock BIOS folder) and optionally `TOP_UI_DUMP` are set; it skips otherwise.
