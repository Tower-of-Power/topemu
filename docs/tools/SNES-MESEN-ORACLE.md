<!-- SPDX-License-Identifier: MPL-2.0 -->
# SNES headless oracle (Mesen2)

M-SNES uses Mesen2 through `mesen-for-ai` for headless differential research
(epic #651, qualification #720). This report records the exports observed on
Linux x86-64 on 2026-12-20. Its confidence is high for the named build, fixture,
and API paths. The results characterize the oracle's output.

## Clean-room boundary

- **Stage 1 only.** Research tasks may inspect Mesen2 source and run the
  oracle. They can provide behavioral specifications in their own words and
  record fixture hashes, observations, and digests.
- **Stage 2 isolation.** SNES implementers never open Mesen2 source or run the
  oracle. They work from TopEmu's hardware specifications, tests, and
  pre-recorded evidence. See [CLEAN-ROOM.md](../process/CLEAN-ROOM.md).
- **Media.** Qualification used only project-authored cartridge fixtures. The
  SPC700 ran the IPL built into Mesen. No external IPL or commercial media was
  supplied. Record fixture hashes and keep ROMs, emulator binaries, and raw
  captures outside the repository.

## Pin

| Item | Value |
|---|---|
| `mesen-for-ai` | [`3856ee25a00e7afb98b70514f73dd87ccc32a603`](https://github.com/paulomanrique/mesen-for-ai/tree/3856ee25a00e7afb98b70514f73dd87ccc32a603), clean checkout at `$HOME/code/mesen-for-ai` |
| Mesen2 / MesenCE | [`20ba206cef5ba207c21203176d02cb9f43dda9fb`](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb), version 2.2.1, at `$HOME/code/tools/mesen-src/bin/linux-x64/Release/Mesen` |
| Local source patches | The checkout matches the wrapper's `mesence-lua-input-subport.patch` and `mesence-pce-read6-zero-length.patch` by reverse apply check. The patches adjust Lua input argument handling and PC Engine CD READ(6). The qualification used no scripted input. |
| Build inspected | Existing framework-dependent Linux x64 Release app, targeting `net8.0` and run with .NET 8.0.33. `MesenCore.so` has Clang 23.1.5 and GCC 16.2.1 identification strings. `makefile:54` and `makefile:201` describe the Release `-O3` path, conditional LTO, and `dotnet publish` targets. The original build invocation and its effective flags were unavailable. |
| Binary SHA-256 | `Mesen`: `f6ad16a68c5a306a01791a341d70662d956960e9d9cb215651b2d030629fa0c2` |
| Managed assembly SHA-256 | `Mesen.dll`: `036f6e56e44d20271329988008fe56491895aaffc187eeb9f0862241fb986f8b` |
| Native core SHA-256 | `MesenCore.so`: `0eecec73d3ab0700bd931dbe5cbde1a32e7546652dec87d74c3722a22a50a233`, also verified for the core extracted to the isolated home |
| Stock runner settings | `Snes.RamPowerOnState=1` (all zeros), `Snes.EnableRandomPowerOnState=false`, `Debug.ScriptWindow.AllowIoOsAccess=true`, `AllowNetworkAccess=true`, `ScriptTimeout=60`. Region defaults to Auto. Video filter defaults to None. |
| Fixed-region and video profile | Add `--snes.region=ntsc --snes.disableframeskipping=true` to the emulator invocation. Use `pal` when qualifying PAL. Keep the fresh home and stock zero-initialization settings. |
| Modeled chip IDs | S-CPU 2 at `$4210`, PPU1 1 at `$213E`, and PPU2 3 at `$213F`. The core fixes these IDs and has no SNES CPU/PPU revision selector. These register values identify the model used for the run. |

Requalification after a pin change should record the source and artifact
identities, settings, fixture hash, run boundary, and any changed results.

## Reproducible headless run recipe

Use Python 3.11 or later, Xvfb with `xvfb-run`, and the tested Mesen files
with their .NET runtime. Set `ROM` and `LUA_PROBE` to absolute paths for a
project-authored fixture and a Stage 1 Lua probe. Keep them and all captures
in a disposable directory outside the checkouts.

```sh
export WRAPPER="$HOME/code/mesen-for-ai"
export SNES_REAL_MESEN="$HOME/code/tools/mesen-src/bin/linux-x64/Release/Mesen"
export SCRATCH="$HOME/.cache/topemu-scratch/snes-oracle-720"
mkdir -p "$SCRATCH"
export TMPDIR="$SCRATCH"
export MESEN_BIN="$SNES_REAL_MESEN"

MESEN_MCP_SESSION_ROOT="$SCRATCH/direct" \
  "$WRAPPER/scripts/run_headless.sh" "$ROM" "$LUA_PROBE"
```

The runner writes `home/.config/MesenCE/settings.json` in the session root,
clears `XDG_CONFIG_HOME`, changes to the session work directory, and launches
`xvfb-run -a Mesen --testrunner ROM LUA --timeout=30` by default. It directs
emulator output to the session logs. A direct probe should register callbacks
at script load, collect its last sample inside the selected `endFrame`
callback, close its output files, and call `emu.stop(0)`.

For the fixed-region profile, use an executable shim in scratch. The runner
writes its own settings file on every launch. The tested CLI switches apply
before the ROM loads and work for both the direct and MCP paths.

```sh
cat > "$SCRATCH/mesen-ntsc" <<'SH'
#!/bin/sh
exec "$SNES_REAL_MESEN" "$@" --snes.region=ntsc --snes.disableframeskipping=true
SH
chmod +x "$SCRATCH/mesen-ntsc"
export MESEN_BIN="$SCRATCH/mesen-ntsc"

cd "$WRAPPER"
PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=src python3 -m mesen_mcp.daemon
```

Use one JSON-RPC request per line on the daemon's stdio. Send `initialize`
and `tools/list`, then call tools with `tools/call` and
`params = {"name": "...", "arguments": {...}}`. Load the fixture with
`session.load_rom(rom=...)`, retain its session handle, and call `run.status`.
Arm watches, then call `run.step_frames(frames=4, reset=true)` for the
reset-to-held-frame sample. Call `console.state`, `watch.list`,
`cpu.read_memory` and `video.export_frame(path=...)` while held. Pass the
session handle to each call. Call `session.shutdown` and remove the disposable
run directory when finished. The daemon uses a per-session loopback socket for
its Lua bridge.

For cold-boot evidence, use the direct runner with a fresh home. On this SNES
fixture, the stock MCP session returned at bridge frame 1, master clock
306900, with the fixture's WRAM marker already set. Arming watches and then
stepping with `reset=false` missed the startup writes. `reset=true` replays
the reset routine from a soft reset in the existing machine.

## Capability matrix

Status refers to the current MCP export. The API column also identifies
workarounds verified by direct Lua execution. Partial means an export omits
information required by the capability.

| Capability | Status | How / API | Gap & minimal oracle-side patch idea |
|---|---|---|---|
| S-CPU per-instruction trace | Partial | A `watch.create` exec watch on `snesMemory` returns PC, opcode, CPU cycles, and master clock. Direct Lua uses `emu.callbackType.exec` across the CPU bus. | `trace.start/stop/list` only track endpoints. Back trace handles with an exec callback, and stream or page ordered rows with a record count and explicit overflow. |
| SPC700 per-instruction trace | No | Direct Lua accepts `emu.cpuType.spc` and `emu.memType.spcMemory` for exec callbacks. SPC cycles advance even when several rows share the same SNES master-clock sample. | Add `spcMemory` to the bridge aliases and share the instruction recorder. Use the SPC-native counter for instruction order and mark the host clock as a callback sample. |
| PPU register writes with V/H dot | Partial | `watch.create` captures the bus write and clocks. Direct Lua adds `ppu.scanline` and `memoryManager.hClock` from callback-time `emu.getState()`. | Add V and H to the same watch row, with H in master clocks and converted dots. Use the PPU's dot conversion, including the long dots. A small Lua timing accessor could avoid serializing the machine at every write. |
| DMA transfers per channel | Partial | Watches captured the enable mask, source reads, and destination writes. The single active channel was identified from the fixture's setup. | Carry the access kind and active channel through Mesen's memory callback or expose the SNES debugger event records to Lua. Export source, destination, value, and timing for each beat. |
| HDMA transfers per channel | Partial | The same watches captured the channel 1 table reads and HBlank writes. | Carry a DMA/HDMA discriminator and channel number from the core. Separate HDMA table fetches from payload beats so correlation does not rely on a fixture's addresses. |
| NMI and IRQ delivery | No | Direct Lua `emu.eventType.nmi` and `irq` callbacks reported both. MCP can watch handler code or memory markers. | Register both callbacks in `bridge.lua` and export ordered records with CPU, handler PC, clocks, V/H, and an event kind identifying CPU delivery. An assertion-edge export would need a separate core hook. |
| S-CPU APU port accesses | Yes | Paired read/write watches on `snesMemory` at `$2140–$2143`. | Watch specific bus aliases needed by the fixture. Add a canonical port number if consumers need mirrored address ranges folded together. |
| SPC-side APU port accesses | No | Direct Lua watches on `spcMemory` observed IPL writes to `$F4/$F5`. | The SPC bus alias also enables these watches. Keep CPU identity and direction when combining the two buses. |
| WRAM dump at a frame boundary | Yes | `cpu.read_memory(memoryType="snesWorkRam")` in chunks while held. Lua physical domain `snesWorkRam`. | Chunked reads sufficed for WRAM. A combined snapshot could label the dump with its frame and clock. |
| VRAM, CGRAM, OAM and ARAM dumps at a frame boundary | No | Direct Lua `getMemorySize` and `read` with `snesVideoRam`, `snesCgRam`, `snesSpriteRam`, and `spcRam`. | Add all four bridge aliases and reuse chunked reads. For a common synchronized snapshot, define whether sampling precedes or follows SPC end-of-frame catch-up and record both clocks. |
| Rendered low-res and 512-wide RGB frames | Yes | `video.export_frame` writes P6 RGB. Tested at 256×239 and 512×478 with real single-pixel column changes. | Disable frame skipping for each-frame comparisons. Record dimensions, video settings, and frame boundary with the export. |
| Rendered interlace frame | Yes | `video.export_frame` captured a 512×478 woven image with two distinct field colors on alternating rows. | Record the field boundary and which fields are valid if using the image as a per-field comparison. |
| Raw PPU pixels and separate fields with parity | No | `emu.getScreenBuffer()` returns rendered 24-bit RGB. `console.state` exposed `ppu.screenInterlace`, while the PPM export carried no parity or field metadata. | Expose a raw PPU buffer and field parity, valid-field mask and updated field in Lua. Export the raw pixels plus width, height, pitch, and format. |
| Cold power-on acquisition and repeatable RAM | Partial | Zero fills, cold capture, and repeatability verified by direct Lua. MCP reset-plus-step gave repeatable results on the tested fixture. | Hold the session in the first script invocation before yielding to the CPU, and expose an explicit cold launch with effective initialization settings and boundary metadata. |
| Fixed region, build and chip IDs | Partial | The binary is selected externally, the stock runner uses Auto, and the CLI override forced NTSC with a PAL header. Chip IDs are fixed by the core. | Make the oracle accept and report an explicit region and rendering policy. Include the binary hashes and chip IDs in session provenance. A different modeled revision needs explicit core support and its own qualification. |

## Verification status (2026-12-20, #720)

### Fixture and capture

Four variants of a 32 KiB headerless LoROM were generated in scratch. A small
65816 reset routine enters forced blank, sets a WRAM marker, initializes the
palette and two OAM bytes, and runs a 64-byte channel 0 DMA to VRAM. Channel 1
uses a direct HDMA table for two writes to `$2132` after HDMA initialization.
The reset routine writes `$5A` to `$2142`, reads `$2140–$2143`, and enables
V-IRQ on line 128 and NMI. Handlers acknowledge the status registers and
increment separate WRAM counters. The Mode 5 fixtures draw alternating
one-pixel columns. The interlace variant changes one palette entry during NMI
to distinguish the two fields. The PAL variant changes the region byte.

| Variant | SHA-256 |
|---|---|
| NTSC Mode 0 | `a1da6a73b9b072b6732d834ba74ca85fbea8fe3c2df2c92588405d6eab3a1e76` |
| NTSC Mode 5 | `f830e3349cf7ed04606bddbd254ee89cb9454b9ef178e39e2eb55c84d96e9776` |
| NTSC Mode 5 interlace | `289b08c27241a0e956231bbe941a32d613d95d7582b717eac601bcd30a574be1` |
| PAL Mode 0 | `405037ba7c901b8e5924124906efefed50782d6b391dc15c80a5f4245b461a4c` |

### Q1. Instruction traces

From script load through the fourth `endFrame`, the cold NTSC Mode 0 probe
logged 145 S-CPU and 11,022 SPC700 opcode callbacks. The first three S-CPU
addresses were `$008000/$008001/$008002`, at CPU cycles 0/2/4 and master
clocks 186/200/214. The first three observed SPC rows had cycles 16/24/28
at the same master clock 2644. This is consistent with the SPC running to
catch up. Use its own cycles for SPC instruction timings. This run covers
observed callbacks after script load. It does not expose a continuous trace
before the Lua context is available.

MCP's bounded S-CPU exec watch over the fixture code captured 145 rows from
soft reset through the fourth held frame. `trace.stop` gave scalar clock
deltas for both CPUs, and `trace.list` returned the same handle metadata.
The SPC register query reported a live SPC PC and cycle count, but an exec
watch using `spcMemory` was rejected. Numeric memory IDs were rejected by
the daemon schema even though the bridge accepts them internally. The default
watch capacity is 2,048 events and old events are dropped without a count.

### Q2. Bus events and interrupts

The first forced-blank write to `$2100` was observed at V=0, H clock=290
(dot 72). The probe saw the channel 0 source's first byte read at master
clock 1268 and its `$2118` write at 1272. A later write on line 0 had H
clock 1304 (dot 325). H clock counts master clocks within the scanline.
The pinned PPU uses `h >> 2` through 1292, `(h - 2) >> 2` from 1293
through 1310, and `(h - 4) >> 2` thereafter.

After the first HDMA initialization, the probe saw the channel 1 table fetch
at `$8260` and the two payload writes on lines 0 and 1 at master clocks
358496 and 359864. Both MCP and Lua showed DMA and HDMA effects through
ordinary memory callbacks. Their callbacks omit the channel tag and transfer
kind. The Mesen debugger already keeps encoded channel information in its
event records.

The first IRQ callback came at V=128, H clock=84, master clock 174676. The
first NMI callback came at V=225, H clock=76, master clock 306976. Both
occurred after vectoring, with the corresponding handler in the exec trace.
For APU ports, MCP observed the one S-CPU write and all four reads. The
immediate reads returned zero. Later, the direct probe observed the IPL
writing `$AA/$BB` to SPC ports `$F4/$F5`, and the held SPC state reported
`$5A` at its CPU-to-SPC port 2 latch.

### Q3. Memory and video at the frame boundary

The direct probe dumped all five physical domains at script load and during
the fourth `endFrame` callback.

| Domain | Bytes | Fourth-boundary evidence |
|---|---:|---|
| VRAM | 65,536 | The DMA tile pattern appeared in the first 64 bytes. |
| CGRAM | 512 | Palette entries 0 and 1 held the programmed colors. |
| OAM | 544 | The first two bytes held the programmed sprite values. |
| WRAM | 131,072 | The startup marker and NMI/IRQ counts 3/4 were present. MCP also read all 131,072 bytes in chunks. |
| ARAM | 65,536 | The physical RAM differed from its cold zero fill at the IPL's observed write offsets. |

The held-frame MCP PPMs had exactly width × height × 3 payload bytes. Mode 0
was 256×239. Mode 5 was 512×478 with alternating green and red columns,
including different pixels at x=20 and x=21 on row 20. The interlaced sample
at x=21 had RGB `#840000` on row 20 and `#8c0000` on row 21. In the
direct fixed-profile run, the first field had black on the as-yet undrawn
rows. The subsequent field filled those rows. This distinguishes woven
fields from duplicated scanlines.

The SNES `endFrame` hook runs at the start of VBlank, before the next NMI
delivery and before the core publishes the frame and completes its SPC
end-of-frame work. The Lua screen buffer reads from the current PPU output
through the video filter. Record this sampling phase when comparing memory,
video, or APU state.

### Q4. Deterministic settings and limits

Both independent cold NTSC Mode 0 runs started with all five physical
memories zero-filled. Their two traces, bus and interrupt event records,
four PPMs and fourth-boundary dumps matched. Setting `RamPowerOnState=2`
produced all-ones power-on memory, with the CGRAM high-bit mask applied.
Setting `RamPowerOnState=0` and enabling randomized power-on state produced
different initial contents across two launches. The initialization routes
through the cartridge RAM policy, which can override settings for recognized
title or game-code exceptions. The fixtures hit no exceptions.

The stock runner reported NTSC at 21,477,270 Hz and PAL at 21,281,370 Hz
from the respective fixture headers. The fixed-region profile made the PAL
fixture report NTSC at 21,477,270 Hz in both the direct and MCP paths. The
fixture's revision reads matched S-CPU 2, PPU1 1, and PPU2 3. Keep the build
pin for that modeled revision set.

Two independent stock MCP Mode 0 runs with reset-plus-step matched for
watches, held WRAM and PPMs. Two fixed-profile interlace direct runs matched
for traces, event records, memory, and all four captured boundaries.
Two fixed-profile MCP interlace sessions also matched for watches and RGB
exports across three held boundaries. Frame skipping defaults to enabled in
the core's maximum-speed testrunner and can depend on elapsed host time.
Disable it for timing-sensitive video comparisons as in the pinned profile.
The repeatability results apply to the stated fixtures and capture intervals.

### Q5. Missing exports and gate policy

The matrix lists the smallest changes at the bridge, daemon, or Lua API for
each gap. Direct Lua already provides a research path for opcode callbacks,
interrupt delivery, and the omitted physical memory domains. Per-channel
transfer identity, raw field metadata, and a cold MCP hold need additional
oracle-side work.

**For any missing export, dependent M-SNES cuts treat the Mesen oracle as an
investigation tool, not as a gate.** This includes fields missing from an
otherwise available export, such as a channel tag on a bus watch or field
parity on a rendered frame.

## References

All source paths refer to the pins above.

- Wrapper session setup and protocol:
  [`scripts/run_headless.sh:30`](https://github.com/paulomanrique/mesen-for-ai/blob/3856ee25a00e7afb98b70514f73dd87ccc32a603/scripts/run_headless.sh#L30),
  [`bridge.lua:257`](https://github.com/paulomanrique/mesen-for-ai/blob/3856ee25a00e7afb98b70514f73dd87ccc32a603/bridge.lua#L257) (aliases),
  `bridge.lua:482` (video), `bridge.lua:503` (step), `bridge.lua:521`
  (watch fields), `bridge.lua:819` (trace endpoints), `bridge.lua:1013`
  (frame holds), `src/mesen_mcp/daemon.py:31` (schemas).
- Settings and startup: `UI/Config/SnesConfig.cs:32`,
  `UI/Config/ConfigManager.cs:151`, `UI/Config/Debugger/DebugConfig.cs:104`,
  `UI/Utilities/TestRunner.cs:21`, `Core/Shared/SettingTypes.h:346`,
  `Core/Shared/EmuSettings.cpp:583`, `Core/SNES/BaseCartridge.cpp:635`,
  `Core/SNES/SnesConsole.cpp:87`, `:200`, and `:579`.
- Lua callbacks and clock sampling:
  [`Core/Debugger/LuaApi.cpp:405`](https://github.com/SourMesen/Mesen2/blob/20ba206cef5ba207c21203176d02cb9f43dda9fb/Core/Debugger/LuaApi.cpp#L405),
  `Core/Debugger/LuaApi.cpp:1077` and `:1206`,
  `Core/Debugger/ScriptManager.h:45`, `Core/Debugger/Debugger.cpp:572`,
  `Core/SNES/Debugger/SpcDebugger.cpp:242`, and `Core/SNES/SnesCpu.cpp:47`.
- PPU timing, power-on, and chip IDs:
  [`Core/SNES/SnesPpu.cpp:55`](https://github.com/SourMesen/Mesen2/blob/20ba206cef5ba207c21203176d02cb9f43dda9fb/Core/SNES/SnesPpu.cpp#L55),
  `Core/SNES/SnesPpu.cpp:94`, `:494` and `:1846`,
  `Core/SNES/SnesMemoryManager.cpp:478`, and
  `Core/SNES/InternalRegisters.cpp:192`.
- Transfers and rendered output: `Core/SNES/Debugger/SnesEventManager.cpp:30`,
  `Core/SNES/SnesDmaController.cpp:267`, `Core/SNES/SnesConsole.cpp:67` and
  `:222`, and `Core/Debugger/LuaApi.cpp:592`.
