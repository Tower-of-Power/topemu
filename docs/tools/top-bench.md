<!-- SPDX-License-Identifier: MPL-2.0 -->
# Measuring Mega Drive performance

`top-bench` runs the native MD session headlessly, with software video, PCM and the normal field digests. The default `dual` fixture runs both CPUs. `idle` stops the 68000. Both programs are generated from the repository's test cartridge helpers. For a game, name its SHA-1 and put the uncompressed image in `$TOP_BENCH_CORPUS/<sha1>.bin`. The loader checks the hash before execution. To measure Virtua Racing with the SVP internal ROM, set `TOP_BENCH_SVP_IROM` to the owner's firmware file. An SVP run without firmware uses the native loader's cartridge-boot fallback and has a different baseline. Images and firmware stay outside git.

```sh
cargo build --locked --release -p top-bench
target/release/top-bench dual --json baseline.json
target/release/top-bench dual --compare baseline.json --threshold 3
TOP_BENCH_CORPUS=/path/to/private/cartridges target/release/top-bench "$sha1"
```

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
