# SNES instruction-count gate (#900)

The baseline remains unmeasured. Cargo validation and live instruction counts
are deferred to the consolidated [M-SNES epic #651] check.

## Workloads

| `top-bench` scenario | Guest work |
|---|---|
| `snes-light-lorom` | Slow LoROM, a continuous 65C816 WRAM loop, a two-color Mode 1 BG and an SPC700 ARAM loop with one looping BRR voice. |
| `snes-hdma-heavy` | The same CPU and SMP loops, a Mode 7 BG with fixed-color math, and four direct HDMA channels. The channels write CGRAM address, CGRAM data, horizontal scroll and brightness every visible line. All eight looping BRR voices feed the echo path with feedback and ARAM writeback enabled. |
| `snes-sa1` | Reserved until [#922]. |
| `snes-superfx` | Authored GSU-2 cache-resident graphics loop with alternating full-sliver plotting and planar readback in volatile Game Pak RAM, alongside the light LoROM video and audio workload. |
| `snes-dsp1` | The light LoROM workload with a DSP-1 that runs an authored microprogram without idling. The Play fast path refuses this board, so it measures the reference loop, as DSP-n, CX4, ST018, MSU-1 and Super Game Boy cartridges do. The export writes the cartridge only, so it has no comparison with another emulator. |

Use the [authored fixture source] to generate a headerless cartridge in
scratch. Export and run use the same generator. The Super FX workload is
wired under [#926]. Live instruction-count measurement is deferred to
the consolidated [M-SNES epic #651] check.

```sh
top-bench snes-hdma-heavy --snes-export "$scratch/snes-hdma-heavy.sfc"
sha256sum "$scratch/snes-hdma-heavy.sfc"
```

## Qualify each replay

- Use optimized builds on the same host and pin the emulation thread to the
  same CPU. Record build revisions, binary hashes, compiler options and
  effective settings. Use Mesen2 at
  `20ba206cef5ba207c21203176d02cb9f43dda9fb`, ares at a recorded full commit,
  bsnes v115, and snes9x at a recorded build revision as a black box. The
  [Mesen2 oracle guide] documents cold boot and capture capabilities.
- Use identical exported cartridge bytes, cold power-on, zero-filled RAM,
  stock IPL, no battery SRAM, one neutral pad on port 1 and port 2 disconnected.
  The Super FX workload installs 32 KiB of volatile Game Pak RAM.
  TopEmu validates the owner-supplied IPL at `TOP_SNES_STOCK_IPL`. Its default
  open IPL can be used for local smoke runs.
- Match the NTSC three-chip board with 2/1/3 CPU/PPU IDs and record the
  effective clocks. TopEmu defaults to `ntsc-3chip-213` at a 32 kHz DSP rate.
  For references using 32,040 Hz, use a separate gate report with
  `TOP_SNES_BOARD=ntsc-3chip-213-32040`. Record the Mesen2 NTSC master-clock
  rounding and any differences in board selection, clock or accuracy.
  Qualify clock rounding only after checking identical field work and
  output. Use the common exact NTSC frequency for the denominator.
- Disable run-ahead, rewinds, frame skips, overclocking, cheats, hacks,
  enhancement options, filters and display pacing. Render every progressive
  256×224 field and produce stereo audio throughout. Match the output
  boundary at the core with a headless field and PCM sink. TopEmu uses
  VID2 field publication and its canonical signed-16-bit 48 kHz stereo
  stream. Qualify video against the same active aperture in a common pixel
  format, and check PCM sample counts, signal and alignment for an
  equivalent stream. Record any reference resampling differences. Verify
  setup and representative fields before collecting counts. Keep output
  conversion or digest work in the same scope on each side.
- From the first physical field boundary at power-on, warm up 120 fields
  and count the next 600 complete fields in each of five cold replays.
  Require the same start and end master edges relative to that boundary.
  Retain the output check and count for every run. When a reference cannot
  expose equivalent settings, output or replay bounds, document its
  exclusion in the capture instead of using it for the gate.

## Count the interval

Use the project's [user-mode retired instruction method]. Collect
`instructions:u` on the single emulation thread. An adapter for each
reference needs field stepping and the same measured boundary. Keep
initialization, warmup, result serialization, UI and unrelated threads
outside the counted region. Reject failed counters, lost or multiplexed
measurements and repeated replays with different output.

TopEmu's `--snes-hold` emits `READY <pid>` after warmup and waits for one
newline on stdin. It emits `DONE` after the last field and waits for a
second newline. Run it pinned, with the IPL and board environment set.

```sh
taskset -c "$cpu" top-bench snes-hdma-heavy --warmup 120 --fields 600 \
  --snes-hold --json "$scratch/replay.json"
```

Create a pair of control/ack FIFOs and attach the disabled counter in a
separate controller. Set `tid` to the thread from READY. In TopEmu it is
the reported PID.

```sh
perf stat -D -1 --control="fifo:$ctl,$ack" -e instructions:u -t "$tid" \
  -x, -o "$scratch/count.csv"
```

Send `enable\n` to the control FIFO, wait for its acknowledgement, then
release READY. On DONE send `disable\n`, wait for its acknowledgement,
then release DONE. Wait for perf to write the count before starting the
next cold replay. The fixed handshake overhead is included. Report the
median retired instruction count divided by
`(end_tick - start_tick) × 11 / 236250000` emulated seconds.

## Attribute the TopEmu cost

Record a separate replay of the same optimized binary with symbols and
line tables available. Use the same control/ack and replay interval with
`perf record -D -1 --control="fifo:$ctl,$ack" -e instructions:u -c 100003
-t "$tid" -o "$scratch/profile.data"`. Check that it reproduces the field
and PCM digests from the count replays. Use
`perf script -i "$scratch/profile.data" -F period,ip,sym,dso,srcline` to
audit the sampled instruction IPs. Resolve inlined frames from the
binary's line tables where needed. Sum each sample's period once, using
its innermost resolved source operation.

| Report row | Attribution |
|---|---|
| CPU | 65C816 execution in `top-w65c816` |
| PPU | Raster and pixel work in `top-sppu` and the SNES PPU adapter |
| SMP | SPC700, SMP timers and SMP-local port work in `top-spc700` |
| DSP | DSP voices, BRR, FIR and echo in `top-sdsp` |
| coordination | Board scheduling, arbitration and DMA, shared bus work, audio mixing, output publication and harness |
| unresolved | Samples whose source owner cannot be established |

Save the profile and attribution alongside the results. Use the
unresolved row to expose attribution gaps. Repeat with usable symbols
or a longer sample set if those gaps prevent identifying an owner.
The component breakdown scales the weighted instruction sample shares
by the exact median-derived TopEmu rate. It estimates exclusive cost,
and the gate ratio uses the measured whole-thread counts.

## Apply the decision

Run `python3 tools/snes-bench-gate.py CAPTURE.json` for one workload and
board row. The capture has an `engines` object keyed by `topemu`, `mesen2`,
`ares`, `bsnes` and `snes9x`, plus `profile_weights` keyed by the six
attribution rows above. Each engine has a `revision` string and a
`qualified` boolean. Qualified engines supply an `instructions` array of
five positive integer counts and a `replay` object with the verified
common settings and interval. Use the metadata from `replay.json` with
`output` removed as the shape of the common replay object. Excluded
engines supply a `reason` string. Keep the replay evidence and binary
provenance with the capture.

| TopEmu Play / cheapest qualified accuracy reference | Decision | Exit |
|---|---|---|
| ≤ 1.0× | Done | 0 |
| > 1.0× through 1.5× | Open a performance issue with the profile and an owner component | 1 |
| > 1.5× | Block the next core cut on an architecture review | 3 |

Mesen2, ares and bsnes can qualify for the denominator. Report qualified
snes9x costs as black-box context. Exit 2 means the capture is incomplete,
invalid or lacks a qualified accuracy reference.

[M-SNES epic #651]: https://github.com/Tower-of-Power/topemu/issues/651
[#922]: https://github.com/Tower-of-Power/topemu/issues/922
[#926]: https://github.com/Tower-of-Power/topemu/issues/926
[authored fixture source]: ../../tools/top-bench/src/snes/fixture.rs
[Mesen2 oracle guide]: SNES-MESEN-ORACLE.md
[user-mode retired instruction method]: ../../tools/sh2-bench.py
