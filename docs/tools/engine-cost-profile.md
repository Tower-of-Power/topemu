<!-- SPDX-License-Identifier: MPL-2.0 -->
# Engine vs system cost profiler

Use `tools/engine_cost_profile.py` to see which shared services and which
parts of an emulated machine consume samples. It needs Python 3.11 or newer
(standard library only). Only live capture needs Linux `perf`. Run from a
TopEmu checkout matching the binary so that the crate metadata agrees.

## Capture on Linux

Build just the benchmark with symbols in an external target directory, or
point `--binary` at an existing build. Use a quiet host and the same CPU,
compiler, flags, firmware and workload for both revisions.

```sh
export CARGO_TARGET_DIR="${TMPDIR:-/tmp}/topemu-profile"
CARGO_BUILD_JOBS=2 CARGO_PROFILE_RELEASE_DEBUG=line-tables-only \
  cargo build --locked --release -p top-bench --bin top-bench
bench="$CARGO_TARGET_DIR/release/top-bench"
tools/engine_cost_profile.py profile --system md --binary "$bench" \
  --frames 600 --json "${TMPDIR:-/tmp}/baseline.json"
tools/engine_cost_profile.py profile --system gba --workload gba-heavy \
  --binary "$bench" --frames 900 --top 15
```

The wrapper uses the [top-bench](top-bench.md) workload name as its first
argument and passes `--fields`, `--json` and, where supported, `--wall-only`.
Examples of defaults include `md` → `dual`, `gba` → `gba-light`, `psx` → `psx`,
`tdo` → `tdo-cel` and `snes` → `snes-light-lorom`. The N64 and NGCD fixtures
measure **rewind**. Both default to 1,200 fields and NGCD requires at least
that many. Other fixtures default to 600. Use `--workload` for another row.
For a family that supports a single cartridge, supply its key and the SHA-1
of an image in `$TOP_BENCH_CORPUS/<sha1>.bin`. This passes `--family` for
non-MD cartridges. Add `--bios-dir` where required. The SHA-1 form of
`--workload` cannot load multi-ROM arcade sets. For those, use the headless
command form below with a runner that can load the set.

For any system, including 32X, Dreamcast, Saturn, Neo Geo or an arcade
board without a suitable fixture, pass a repeatable headless command after
`--`. The system label never changes stack ownership. Supply the actual
number of frames the command runs if known.

```sh
tools/engine_cost_profile.py profile --system arcade --binary "$bench" \
  --workload "$sha1" --bios-dir "$firmware"
tools/engine_cost_profile.py profile --system tdo --frames 608 -- \
  "$bench" tdo-cel --warmup 8 --fields 600 --wall-only
```

**The command runs twice.** The first run collects whole-process wall time
and user-mode instructions, cycles, branches, branch misses, cache misses
and instructions per cycle. The second runs `perf record` at 499 Hz and
decodes call chains with `perf script`. Both runs include startup, warmup,
all threads and any replays. Use deterministic inputs and avoid commands
with persistent side effects. Workload output goes to stderr. Temporary
captures are removed after analysis.

The default probe tries user cycles and falls back to `cpu-clock` if
hardware counting fails. The report names the event and omits unavailable
counters. To request just one event use `--event cycles` or
`--event cpu-clock`. If both are blocked, check the host's
`perf_event_paranoid` policy or analyze an existing capture. A failed
workload is never retried. Use `--frequency` to adjust sampling overhead.
DWARF is the default. For `--call-graph fp`, build with
`RUSTFLAGS="-C force-frame-pointers=yes"`.

## Analyze existing stacks on any OS

```sh
perf script -i "${TMPDIR:-/tmp}/perf.data" > "${TMPDIR:-/tmp}/stacks.txt"
tools/engine_cost_profile.py analyze --perf-script "${TMPDIR:-/tmp}/stacks.txt" --system psx
tools/engine_cost_profile.py analyze --folded "${TMPDIR:-/tmp}/stacks.folded" \
  --frames 600 --wall-seconds 8.4 --json "${TMPDIR:-/tmp}/baseline.json"
```

Use a single event and the default `perf script` format. Each sample has
weight one. Folded input uses the stackcollapse-perf.pl convention
`root;caller;leaf count`. Keep demangled symbols. The tool also handles
legacy Rust paths and simple nested v0 names. Complex mangled names can
remain unattributed. `profile` accepts the same file options offline.
Pass `--workload` to label a saved capture for comparison.

On macOS, attach `sample` to a running headless workload that lasts longer
than the capture. The example samples for 10 seconds at 1 ms intervals.

```sh
sample "$pid" 10 1 -file "${TMPDIR:-/tmp}/topemu.sample"
tools/engine_cost_profile.py analyze --sample "${TMPDIR:-/tmp}/topemu.sample" \
  --system dc --json "${TMPDIR:-/tmp}/dc.json"
```

Only the call graph is used. Each thread contributes its own samples.
Subtracting immediate child counts keeps the self weight at internal nodes.
Sleeping threads and waits may dominate macOS samples. Compare like captures
on the same host. A sample count alone gives no frame duration. Supply
`--frames` and `--wall-seconds` for the **same interval** to estimate ms/frame.

## Read and compare reports

- **Self** charges each sample to its leaf. **Caller** moves only runtime
  leaves (Rust std/core/alloc, recognized C library routines and kernel
  frames) to the nearest enclosing TopEmu function. For example,
  `top_core::exec::run;top_vdp::draw;memcpy 8` gives eight runtime self
  samples and eight system video caller samples. Runtime without an owner
  stays runtime. Unknown leaves stay unattributed. Each column uses the
  full sample count, including both residual rows.
- Engine covers the kernel, bus and state services, block execution and JIT,
  and common host code including the harness and sinks. Recognizable
  performance, observer, trace and CDL paths have a separate instrumentation
  row inside engine. System covers CPU, video, audio and board I/O.
- Cargo package and target names, `package.metadata.top-arch` layers,
  chip roles and description keywords determine ownership. Family, OS,
  machine and unrecognized hardware default to board I/O. Shared CPU chips
  still implement the emulated system. Legacy `top_core::md` and other
  family modules count as system, including their local schedulers.
  `top_gfx::pvr2` is video while `top_gfx::draw3d` is common host work.
- Estimated component ms/frame equals the sample share times the frame
  time. The wrapper uses the benchmark's plain ms/field when available.
  Its sample mix still includes setup and replay. SNES and rewind use
  whole-command time including warmup, counting both N64 RAM configurations.
  For custom commands the denominator is exactly `--frames`. The 16.67 ms
  budget is a 60 Hz reference. Parallel CPU work, waits and asynchronous GPU
  execution limit how well sampled CPU shares explain wall time.

Repeat the same capture on the candidate build with a different JSON path.

```sh
tools/engine_cost_profile.py compare "${TMPDIR:-/tmp}/baseline.json" "${TMPDIR:-/tmp}/candidate.json" \
  --top 12 --json "${TMPDIR:-/tmp}/delta.json" > "${TMPDIR:-/tmp}/delta.md"
```

Deltas are candidate minus baseline. A positive ms/frame delta means added
cost. A larger share in percentage points (pp) can coincide with a speedup
if other work shrank. Without two timings only shares are compared. Check
that the workload and final state match before drawing conclusions. When
`top-bench` supplies a final-state hash, the profile JSON retains it as
`state` from the `perf stat` run. Compare those values manually. The tool
rejects conflicting recorded systems, workload labels or live events.
Hot functions rank by caller weight. Movers rank by absolute caller time
change when available, otherwise by absolute share change.

Standard output is Markdown. Sorted `engine_cost_profile_v1` JSON stores
the full `samples` denominator, timing, raw `self` and `caller` counts per
bucket and function, and live counters when available. `--top` limits only
the tables. Comparison JSON uses `engine_cost_diff_v1`.

## Measurement limits

[Issue #4315](https://github.com/Tower-of-Power/topemu/issues/4315)
describes how coarse clocks can give a median clock-read cost of zero.
Residual overhead across many short stage marks can skew the panel.
External sampling adds no per-stage reads and uses no panel percentages.
Existing hooks can still cost time, especially in a benchmark's profiled
replay. Prefer a single plain run for investigating that bias. This
diagnostic cannot establish the exact cost of a mark.

LTO and cross-crate inlining can erase the original owner. Missing symbols,
truncated call chains, generated code and low sample counts reduce confidence.
Inspect unattributed and residual runtime shares, repeat longer captures,
and check absolute measurements before treating a change as a regression.
