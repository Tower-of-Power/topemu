<!-- SPDX-License-Identifier: MPL-2.0 -->
# MAME beside TopEmu in the live Workbench

**Decision requested** — Approve a desktop-only, unlinked reference seat.
Start with **B, a user-supplied stock MAME process with a small Lua plugin**.
Make the first experiment prove field identity, input timing and continuous
sound together. If any of those fails on the intended machines, use **C, a
separate libretro worker**, for playback. Retain B for inspection. Use **A**
as a low-effort laboratory baseline with trusted cores. No MAME dependency
belongs in the emulation kernel.

The useful abstraction is one request per guest field. A player presses Coin
once, both seats see it through their own controls, and the bench can stop
with both pictures, both input records and both sound intervals available.
A comparison can be useful even when one side has no trustworthy savestate.
It must say when two observations cannot be compared.

## Scope and evidence

Audited 2026-12-27 at [TopEmu 34fae6ddd](https://github.com/Tower-of-Power/topemu/tree/34fae6dddc09aebd9e27c32ef57a6676b628dbb6).
Ingrid has `/usr/bin/mame`, Arch package `mame 0.289-1` (package inventory,
including the manual under `/usr/share/doc/mame/source`). **UNVERIFIED at
runtime** throughout. No machine, game, benchmark or test binary was run.
The source audit uses upstream tag 0.289. Package-specific changes remain
unverified. No local MAME libretro binary was used.

Confidence applies to each paragraph or table row through its citations.
Local paths describe **verified repository text** at that revision, including
test intentions. External manuals describe documented interfaces. Observations
about either implementation are **single-source** for that pinned build,
including where the manual differs. Recommendations, cost estimates and
experiments are **proposals**, with no hardware accuracy or performance claim.
The clean-room rule applies to adapters, fixtures and mapping data too
(`docs/process/CLEAN-ROOM.md:6–36,59–71,407–415,481–489`).

Short paths below resolve relative to these roots.

| Prefix | Root |
|---|---|
| W | `crates/top-workbench/src/` |
| R | `crates/top-runtime/src/` |
| H | `crates/top-libretro-host/src/` |
| API | `crates/top-host-api/src/` |
| App | `apps/top-app/src/` |
| ADR | `docs/adr/`, by unique number |
| M | [mamedev/mame 0.289, f34f025](https://github.com/mamedev/mame/tree/f34f02505e32c1993c6a782b6814232cbfc74e36/src), under `src/` |
| Lua | [M, frontend/mame/luaengine.cpp](https://github.com/mamedev/mame/blob/f34f02505e32c1993c6a782b6814232cbfc74e36/src/frontend/mame/luaengine.cpp) |
| Manual | [M, docs/source](https://github.com/mamedev/mame/tree/f34f02505e32c1993c6a782b6814232cbfc74e36/docs/source), `luascript/` unless specified |
| CLI | [Manual, commandline/commandline-all.rst](https://github.com/mamedev/mame/blob/f34f02505e32c1993c6a782b6814232cbfc74e36/docs/source/commandline/commandline-all.rst) |
| LR | [libretro/mame cc989eb](https://github.com/libretro/mame/tree/cc989eb6a2682f4f49ed968cfe24176714c933bf/src/osd/libretro/libretro-internal), under `src/osd/libretro/libretro-internal/` |
| ABI | [libretro-common 0dba360, include/libretro.h](https://github.com/libretro/libretro-common/blob/0dba3604873f41c37cd166dfb700a335743cc343/include/libretro.h) |

## What changes with each choice

Effort estimates cover the adapter beyond shared desktop and comparison work.
Fidelity means which reference and output stage one observes. Neither fork
nor upstream establishes the behavior of silicon by itself.

| Choice | Effort | Reference and pixels | Sound | Failure isolation | Distribution boundary | Inspection |
|---|---|---|---|---|---|---|
| A · in-process core | Low for a prototype | Selected LR build, software callback | Synchronous batches, including any padding | Fault or hang can take down TopEmu | Dynamic loading inside MPL host, highest coupling | Published memory only |
| B · stock CLI + Lua | Medium to high, version-sensitive | Installed MAME, raw raster with phase to qualify | Float speaker blocks, separate clock | Separate process, needs timeout | No TopEmu link to MAME, review plugin separately | Best, device state and address spaces |
| C · libretro worker | Medium, reusable for other cores | Same LR build and pixels as A | Same batches as A | One child per seat | Desktop isolated, worker still loads the core | Same as A plus explicit snapshot transport |
| C + B | Highest total, incremental | Choose one backend per seat | Keep each tap identified | Independent children | Both reviews apply | Repeat a finding in stock MAME, align afresh |

**Why B first.** It answers the owner's question about driving the installed
emulator, keeps MAME outside the desktop and can expose named CPU state.
The audio hook exists. The remaining risks are where a field starts and ends,
which bitmap it returns and whether all samples reach the parent in time.
C is preferable when many foreign cores or repeated instances are the priority.
Never combine B's memory with C's picture as if they were one execution.

## What already fits

**The headless comparator already seats a libretro core.** The law accepts
`Bench<S: Seat>` with one concrete seat type. It has no constructor taking
a bare `Box<dyn CoreSession>`. The runtime supplies the type erasure inside
`FieldSeat`, which holds a `Box<dyn RuntimeSession>`. That extra contract
provides a cut, tick rate, field execution and host services. The seat admits
events through the core, forwards the sinks, handles deferred native pictures,
rejects hardware frames and implements checkpoints. Power-on reads the grid
and identity without requiring a movie manifest or taking a state.
See `W/seat.rs:24–75,114–199`, `W/bench.rs:244–329`,
`R/session.rs:257–306,373–449`, `R/bench/seat.rs:27–114,245–270,368–425`.

| Path | Present at the audited revision | Work for live comparison |
|---|---|---|
| Headless pair | `R/bench/compare.rs:109–176,366–380` constructs a real `Bench<FieldSeat>` with a caller-built native session and `HostedRuntimeSession::for_comparison`. One content argument, two mirrored ports, no attached save workers. The hosted opener withholds the save directory and asks for strict video (`R/libretro.rs:133–140`). | Factor out pair capture and comparison. Accept two launch descriptions with a verified media relationship. Withholding a directory cannot prevent a core writing its own defaults. |
| Stepping and evidence | `R/bench/compare.rs:178–300` takes two turns with the same pad levels, temporarily holding a seat when needed, even on a tie. It checks refusal, shutdown, changed hosted rate and interruption. It resolves sealed native video and can compare explicit RAM ranges. `R/bench/compare/output.rs:15–125,139–182` retains RGB and PCM. | This is synchronous, caller-driven, and consumes the log per pair. Add an observer to the live driver before presentation drops frames. Keep one scheduler. |
| Live placement | `Runtime::spawn_libretro` calls the ordinary spawn chain. With `RuntimeOptions.bench`, `Place::install` builds the session on the bench thread and wraps it in the same `FieldSeat`. `BenchRuntime` installs endpoints before power-on, then constructs the mixer and runs turns. See `R/lib.rs:780–783,903–923,954–974,1167–1213`, `R/bench/mod.rs:358–399,456–499`, `R/bench/stage.rs:412–484,576–618,1446–1452`. | A hosted session can follow this path structurally. No new scheduler or blanket trait implementation is needed. Add capability checks, synchronous failure reporting and a way to publish the reference metadata. A powered bench rejects further placement. |
| Desktop launch | The desktop scans libraries and metadata, honors game and extension choices and offers an explicit picker. `LibretroLaunch::spawn` uses that runtime entry. The scripted headless app also opens a hosted **single** game. See `H/catalog.rs:2–35,183–229`, `App/launch.rs:1896–1961,3744–3756`, `App/launch/libretro.rs:64–86,102–121,345–455,503–513`, `App/desktop/libretro.rs:322–379`, `App/headless.rs:1576–1649`. | Supply an explicit reference target. Ordinary extension preference can redirect both launches. Ordinary staging shares user directories and can pass an account name. Keep the comparison separate from those settings. |
| Lock and replace | `App/desktop/locked.rs:385–405,497–540` refuses both an already hosted game and a restage resolving to libretro. It saves games it keeps. `App/desktop/compare.rs:434–480,562–584` rejects matching keys or save paths and shared stores. A replacement while locked can pass a new staged second game to `Second::Replace` without restaging it. | Do not assume a universal runtime ban or rely on this asymmetric route. Gate creation, replacement, unlock and return consistently. Preserve the existing shared-write protections. |
| Desktop plumbing | The forming path already passes a place and shares audio, input, slots and rejoin. It disables early starts and can enable rewind. See `App/desktop/game_switch.rs:397–406,916–962`, `App/desktop/locked.rs:139–159,790–845,908–961`, `R/bench/mod.rs:11–36`. | Reuse the two panes, one input provider and one output device. Make history, integrity and diff availability explicit before launching. Drain both seats' events even when one pane is hidden. |

The headless Unix tests exercise a synthetic core, unequal rates, duplicate
and missing evidence, tolerance, RAM, movie rejection and native video
(`R/bench/compare/tests.rs:26–116,138–410`). These are test designs to reuse.
They do not demonstrate that a particular MAME binary boots here.

## A · What one libretro call buys

The [ABI](https://docs.libretro.com/development/cores/developing-cores/)
defines full-path and extraction flags, callbacks, running and serialization
(`ABI:9530–9550,10980–11029,11115–11133,11306–11371`). A synchronous call
provides an exact observation **of what the core delivered during that call**.
There are important qualifications.

* **Lifecycle and isolation.** The loader wires environment, video, audio and
  input on the owning thread. The live image lease keys on the run entry
  address and rejects reuse. ADR-0006 v1 promises one foreign core per
  process. One native plus one guest fits. A second copy of the library
  provides no supported escape from the rule. A trusted core executes with
  the application's privileges (`H/ffi.rs:417–447,1191–1214,1324–1397`,
  `ADR-0006:518–551`).
* **Content.** The audited LR advertises CMD, ZIP and 7z, requests a full
  path and blocks extraction. Honor the actual loaded core flags, including
  overrides. The catalog defaults missing metadata to false. Desktop staging
  may hash the canonical path or preload a member. Neither proves set identity.
  Resolve the outer set and dependencies before opening either seat
  (`LR/libretro.cpp:715–724`, `H/catalog.rs:209–229`,
  `H/ffi.rs:1408–1426`, `App/launch/libretro.rs:386–455`).
* **Video.** The host accepts RGB1555, RGB565 and XRGB8888 with pitch,
  reports bad callbacks and refuses hardware rendering. An LR GL build can
  reject loading. The software path in this revision deliberately sends a
  null first picture. With no previous image the strict pair can fail with
  `NoPicture`. Later geometry or AV changes are possible
  (`H/ffi.rs:392–414,550–556,854–863,953–961,998–1063,2229–2238`,
  `LR/libretro.cpp:890–958`, `R/bench/compare/output.rs:139–144,175–181`).
  Record startup as unavailable until a real frame exists. Count all turns,
  and allow duplication only against a known predecessor. Never synthesize
  a black match or silently skip a native field.
* **Audio.** Both sample and batch callbacks feed rate-tagged stereo PCM
  spans with a running index. LR uses batches and can append zeros if no
  audio is ready. Preserve the callback lengths, rates and gaps. Perfect
  sample equivalence to a stock MAME speaker tap does not follow
  (`H/ffi.rs:1064–1099,2176–2252`, `LR/libretro.cpp:121–129,164–180,924–933`).
* **Input.** Eight host port slots, poll and latch, individual RetroPad bits
  and masks exist. Untimed pad, mouse, gun, reset, disc and option events
  have handlers. Generic `Device`, `Keys` and timed events are refused.
  Analog, pointer and keyboard callback helpers need an adapter. Advertising
  keyboard capability does not implement key polling. The generic port
  choices are limited. See `H/ffi.rs:39–40,1100–1141,1552–1589,2133–2174,2291–2344`,
  `H/ffi/input.rs:6–11,111–137`.
* **State and inspection.** Serialization size, quirks and context matter.
  LR can return zero or fail, and its attempt to reach a saveable point can
  run scheduler slices. A save itself could move the guest. The wrapper
  claims neither determinism nor preservation on failed load. It offers
  memory views, soft reset and no generic probe or layer tap. Test specific
  descriptors and lengths before enabling RAM comparison
  (`LR/libretro.cpp:1002–1064,1076–1164`, `H/ffi.rs:1482–1504,1702–1715,1958–2009,2090–2131,2255–2300,2348–2358`).

Pin the actual library hash, reported build, options, system and set version.
[MAME core metadata](https://github.com/libretro/libretro-super/blob/489c2f632f0c9bccb97aa422c05e66197471395b/dist/info/mame_libretro.info#L5-L32)
advertises state support and a rolling version. It cannot certify any driver.
The [arcade guide](https://docs.libretro.com/guides/arcade-getting-started/)
distinguishes vintage forks. Even a current core can lag or diverge. Its
BIOS search, hash files, media selection and softlist switches matter
(`LR/retro_init.cpp:126–145,583–593,633–675`,
`LR/libretro_core_options.h:157–169,227–268`).

## B · Drive stock MAME with a fixed Lua command set

The UI sends typed operations to the runtime. A proposed `MameSession`
implements `CoreSession` plus the `RuntimeSession` glue, or sits behind a
shared reference runtime wrapper. It owns a local process handle, cached
descriptors, staged inputs and owned output buffers. A plugin inside MAME
translates a small, versioned protocol to Lua calls. No UI string becomes Lua
source, a debugger command or a shell command. No MAME object or raw pointer
crosses the process boundary.

### Launch and transport

1. Select the user's executable. Verify the reported build and interrogate
   features at startup. The [Lua manual](https://docs.mamedev.org/luascript/)
   explicitly allows breaking changes (`Manual/index.rst:14–35`). Prefer a
   plugin enabled by `-plugins`, `-plugin` and a controlled `-pluginspath`
   including the installed bootstrap. `-autoboot_script` is useful for a
   probe but runs by a timer after reset. Capture the first observable cut,
   including any startup time. Keep notifier subscriptions alive across
   callbacks and reacquire machine objects after recreation
   (`CLI:1322–1334,4158–4219`, `M/frontend/mame/mame.cpp:139–222,317–347,378–399`,
   `Manual/ref-core.rst:14–35`, `Lua:757–762,880–886,898–900`).
2. Pass an argument vector with explicit system, media and audited paths.
   Start qualification with `-noreadconfig -noautosave -skip_gameinfo -nothrottle
   -noautoframeskip -frameskip 0 -video none -sound none -samplerate 48000`.
   Use a private working directory, plugin data, configuration, state, NVRAM,
   inputs, snapshots and writable disk overlays. Disable other plugins,
   independent physical input and UI bindings where supported. The default
   information screen needs `-skip_gameinfo` on a fresh setup. A driver
   warning may still require interaction. Fail preflight on a blocking
   warning, missing media or interactive menu. Never accept prompts
   automatically. See `CLI:1136–1147,1371–1473,1847–1871,1893–1910,2122–2140,2942–2955,2988–3000,4005–4014`
   and `M/emu/emuopts.cpp:43–71,91–97,213–223`.
3. First transport on POSIX — the parent listens on an ephemeral
   `127.0.0.1` port, the plugin connects through `emu.file` in read/write
   mode with a `socket.127.0.0.1:<port>` endpoint. Omit the create flag
   on the client. The bindings have binary reads and writes. The POSIX
   backend checks readability with a zero timeout. A short read is possible
   and an empty Lua string alone cannot distinguish idle from EOF. Use a
   one-use session nonce, message lengths and bounded incremental transfers.
   Require a bounded, low-CPU wait while parked, with a liveness deadline
   independent of field credits. Test long pauses and parent disappearance.
   Reject a transport that spins, hangs or advances a guest while idle.
   Keep diagnostics off this stream. A private pair of named pipes is an
   alternative after testing platform buffering and EOF behavior
   (`Lua:1019–1029,1036–1089`, `M/osd/modules/file/posixsocket.cpp:33–34,59–129,151–185,201–212`).
4. Negotiate version, session generation, build and media fingerprints,
   feature flags, screen tags, input descriptors, speaker channels, rates
   and limits. Each request carries generation, sequence and expected cut.
   Allow exactly one outstanding field. A reply groups the next cut, time,
   frame identifier, geometry, payload status, audio spans, optional reads
   and diagnostics. Validate dimensions, stride, sizes, monotone counters
   and ownership before publishing. Drop stale generations. A partial reply,
   failed input, overshoot, timeout or child exit pauses the pair with a
   reference fault. Never retry a possibly executed turn or report a
   fabricated `FrameDone`. Carry transport errors through a runtime fault
   path to `TurnOutcome::Failed` (`API/lib.rs:223–227`, `W/seat.rs:48–75`).
   A host watchdog and cancellation must remain usable while the bench
   thread is blocked. All host time stays outside guest scheduling.

### Field barrier and input phase

**Prefer a barrier inside the frame callback.** On this tag MAME updates
screens, runs UI and the Lua frame-done hook, checks periodic callbacks, then
calls frame notifiers. The I/O port manager updates through a frame notifier
and skips it while paused. UI single-step can pause **before** that update.
Paused refresh still runs the video loop and may throttle even with
`-nothrottle`. A callback count alone is unsafe
(`M/emu/video.cpp:214–262,586–598`, `M/emu/machine.cpp:411–425`,
`M/frontend/mame/ui/ui.cpp:1655–1660`, `M/emu/ioport.cpp:1805,2146–2186`,
`Lua:917–928,2331–2336`).

Proposed sequence, to qualify on each supported build and driver

1. At a running primary-screen boundary, record the initial time, frame
   counter and any preroll. Park inside `emu.register_frame_done`. Send
   `Ready` and service bounded control requests while the guest scheduler
   cannot advance. The parent owns pause. A parked process must still handle
   shutdown, disconnect and protocol failure without waiting indefinitely.
2. On `RunField`, apply the complete staged controls before returning to
   the same frame's port update. Let the scheduler proceed to the next
   qualified hook. Accumulate sound on the way. Send the completed evidence
   and park again. A parent pause stops issuing credits after the current
   turn. No wall-clock sleeps select a frame. A callback wait will also
   block MAME's own UI, so keep this mode headless.
3. Accept exactly one positive guest interval at the declared cadence.
   Cross-check `machine.time.seconds` and `.attoseconds` with the selected
   screen's frame counter. Probe its access form, since the manual lists a
   property and this binding registers a member function. Ignore repeated
   paused notifications. Reject unexpected time jumps, multiple screens
   without a declared primary, and unknown input-to-field phase. The primary
   update may occur at either VBlank edge, with the frame counter advancing
   at VBlank end (`Lua:1006–1007,1469,1897–1906`,
   `Manual/ref-devices.rst:421–427,454–456`, `M/emu/screen.cpp:1674–1686,1705–1718`).

A second experiment can use `emu.pause()`, `emu.step()`, `emu.unpause()`
and a periodic control pump with `machine.paused` and the machine frame
notifier. Step requests UI single-step and resumes. It has no synchronous
return of a completed field. Require the same input-latch and progress tests
before accepting it. Never let MAME free-run between requests.

### Command translation

This is the proposed complete disposition of the `CoreSession` methods at
`API/lib.rs:97–184`. Unsupported operations must be disabled and refused at
dispatch, including through automation. Let `machine` mean `manager.machine`.

| Core surface | MAME operation or deliberate limit |
|---|---|
| `info`, `caps`, `av_info` | Read `emu.app_name()`, `app_version()`, `app_build()`, `machine.system`, `screens`, `samplerate` and negotiated features. Report no determinism, timed input, managed state or failed-load preservation. Record active raster and aspect separately (`Lua:898–900,1469–1502,1894–1907`, `API/lib.rs:195–205`). |
| `options`, `ports`, `levels` | Cache validated startup options, BIOS and DIP descriptions and per-port controls. Enumerate `machine.ioport.ports` and fields. For enabled DIP/config fields enumerate `settings`, set and read back `user_value`. Reboot for boot-latched changes. No output levels until mapped and tested (`Manual/ref-input.rst:77–91,200–271,402–406`, `M/frontend/mame/luaengine_input.cpp:383–408,513–538`). |
| `media` | Initially absent. Later qualify `machine.images` and image `load`, `load_software`, `unload` plus reset-on-load behavior. Refuse an unsupported tray model or rebuild the pair (`Lua:1499,1992–2014,2054–2064`). |
| `memory`, `probe` | Empty map and no probe initially. Later publish owned read-only snapshots and only supported operations at a paused cut. See inspection below. |
| `push_event` | Validate and stage full levels and transitions for the next permitted turn. Refuse sub-field timestamps or unsupported kinds. Apply via field setters, options or reset as detailed below. |
| `run_frame` | One field credit and checked reply. Honor delivery flags on the parent side. Keep synthesis running. Permit retained runs only initially, no speculation, run-ahead or verification (`API/lib.rs:207–227`). |
| `reset` | `Soft` requests `machine:soft_reset()`. A hard reset via `machine:hard_reset()` recreates the session. Both schedule work. A true `PowerOn` needs a fresh verified launch and storage policy. Acknowledge only after reset notification, descriptor refresh and a known cut. If an extra field is required, refuse in-place reset and restart explicitly (`Manual/ref-core.rst:204–211`, `Lua:880–886,1420–1424`). |
| `save_state`, `load_state`, `release_state` | Initially refuse state operations. Later use qualified opaque bytes for same-instance use, with no managed token. Release local staging only. Refuse file, netplay and other contexts without independent qualification (`API/lib.rs:229–269`). |
| `execution`, `lighter_execution`, `switch_proved`, `integrity` | No TopEmu execution profile, alternative or proved switch. Report reference status through an explicit runtime policy. Carry no integrity claim. |
| `take_guest_diagnostics`, `layers`, `aux` | Surface validated diagnostics separately from ordinary child logs. Return no unsupported diagnostics or taps. A second MAME screen does not imply a TopEmu layer or docked part (`ADR-0078:62–80`). |

Every live bench command and Compare action has an owner. The following
covers `R/bench/mod.rs:124–185`, `R/bench/stage.rs:1152–1238,1544–1698`
and `crates/top-ui/src/shell/compare.rs:141–175`. Names on the same row
share a policy, with any additional Lua work stated explicitly.

| UI or runtime request | Translation |
|---|---|
| `Activate`, `Controllers`, `Route`, `SetTypingSeat` | Host focus and routing. Release displaced controls, then translate each seat's accepted sample. No additional device polling in MAME. |
| `LockTime`, `ChangeGame`, `Leave` | Preflight, rebuild or close the pair. While parked request `machine:exit()`, return from the callback and wait for process exit. Do not retain stale Lua objects (`Manual/ref-core.rst:199–207`). |
| `TogglePause`, `TogglePauseBoth`, `Pause`, `Resume` | Pause or resume the bench at cuts. Withhold or issue credits. The optional UI-step pump uses the pause calls above. |
| `Step`, `StepAhead`, `Wait`, `Hold`, `Release`, `AdvanceOnly`, `Advance` | Bench step takes one scheduled turn. A target run proceeds in law order to that seat. Wait and advance-only use the H rules below. Only an actual reference turn sends a field credit. |
| `Reset`, `FastForward`, `SetEarlyStarts` | Use qualified reset as above. Fast-forward changes host pacing only. Keep early starts off in the first profile. |
| `Balance`, `SetBalance`, `SetAudioBufferTarget` | Host mixer and device controls only. |
| `SameClock`, `SetSameClock` | Civil RTC synchronization is separate from field alignment. Refuse enabling until every relevant RTC can be initialized and changed reproducibly. |
| `SaveState`, `LoadState`, `SaveBoth`, `LoadBoth`, `Save`, `Load` | Gate reference import/export and whole-bench operations on cut-safe state support. A native-only import remains a separate logged H6 jump if enabled. |
| `RewindField`, `RewindBoth`, `RewindHold`, `StepBack`, `SetRewind` | No independent rewind while locked. Refuse positive history requests without coordinated recovery. Allow stopping or disabling. |
| `ObserveFields`, `TakeLog` | Host input roll and accepted-event log. Neither asks MAME to record a movie. |

For the per-seat dispatcher, `UserPause` and `NoticePause` follow pause,
`RunField` follows target stepping and `Input` follows event admission.
`SetBindings`, `SetSeatBindings`, `ConfigureInput`, `Console`, `PanelKeys`
and `SetControl` feed the local mapper. Keep `SetMasterVolume` and playback
local. `ReadClocks` has no generic guest RTC binding. `NativeCapture` can
offer only a qualified raster. Refuse debugger `Step`, rule edits, label
breakpoints, last-writer tracking, KDebug and mutating workspace requests
on the reference. Leave native debugging intact.

### Inputs, DIP settings and inspection

* A field binding names a port tag, mask, input type, player and activation
  condition. Resolve enabled fields anew after reset or a DIP change. Send
  full logical digital levels with `field:set_value`, including zero on
  release. `field:clear_value()` returns control to normal input. A physical
  binding can still assert a digital input. Isolate those bindings and test
  neutral release, coin impulses, toggles, opposing directions and service
  separately. Analog values must be right-aligned in the field's own range.
  Handle reversal, centering, sensitivity, wrap and relative deltas once
  (`Manual/ref-input.rst:265–276,402–406`,
  `M/emu/ioport.cpp:772–790,1236–1243,3819–3838`,
  `M/frontend/mame/luaengine_input.cpp:386–428,487–538`).
* For `HostEventKind` (`API/lib.rs:381–712`), map `Pad` and declared
  `Device` controls per system. For `Keys`, convert down sets to held
  matrix fields including modifiers and simultaneous releases. Text paste
  cannot represent chords. Qualify `Gun`, `Mouse`, `Paddle`, `Trackball`
  and multi-tap ports only with explicit geometry, units and socket mapping.
  `Option` and `Reset` use the table. Reject `Clock`, `Attach`, `Insert`,
  `PortDevice`, disc changes, cheats, raw keyboard protocols and every
  other family-specific event until explicitly mapped. Never acknowledge
  an ignored event.
* For optional inspection use `machine.devices[tag].state[name].value`
  for exposed registers and `.spaces[name]` with typed reads or
  `read_range` for explicitly matched RAM. Distinguish logical, physical
  and direct reads. Specify address units, bank, width, endianness and
  CPU tag. Avoid MMIO and prove observation has no side effects. An ordinary
  space read can run a handler. Prefer named shares when suitable.
  `machine.debugger` is optional and requires debugging enabled, usually
  `-debug`. Its execution state and device breakpoints are separate from
  normal Lua inspection. An instruction stop is not a shared field cut.
  No arbitrary debugger console, poke or expression endpoint. Return
  unavailable on ambiguous registers or unsafe reads. See
  [devices](https://docs.mamedev.org/luascript/ref-devices.html),
  [memory](https://docs.mamedev.org/luascript/ref-mem.html) and
  [debugger](https://docs.mamedev.org/luascript/ref-debugger.html)
  (`Lua:1481–1489,1584–1612,2094–2114`, `Manual/ref-mem.rst:25–42,57–117`,
  `Manual/ref-debugger.rst:6–9,243–269,282–304`, `API/debug.rs:1575–1599`).
  Start with bounded snapshots at matched cuts. Add a `Probe` subset only
  once its pause and error semantics are met.

### Does `screen:pixels()` work with `-video none`?

**Source verdict — yes for an updated, live raster on the audited SDL path,
with a significant buffer-phase caveat.** The CLI describes no display
drawing. The null renderer has a no-op draw, but SDL still initializes window
objects and creates a render target with a selected view. The default target
is not marked hidden. MAME considers a screen live when a non-hidden target
shows it. The emulation-side screen update still calls the partial update
and builds quads. Skipping and a non-live screen can suppress updates.
The snapshot-only hidden target cannot by itself establish liveness
(`CLI:2122–2135`, `M/osd/modules/render/drawnone.cpp:28–45,60–73`,
`M/osd/sdl/video.cpp:47–78`, `M/osd/sdl/window.cpp:598`,
`M/osd/modules/osdwindow.cpp:94–102,119–129`, `M/emu/render.h:682`,
`M/emu/render.cpp:3404–3417,3448–3454`, `M/emu/video.cpp:159–166,617–640`,
`M/emu/screen.cpp:1152–1167,1778–1809`).

`screen:pixels()` reads the current visible bitmap into a Lua binary string
and returns width and height. It cannot force a render. Expect four bytes
per pixel in host byte order, row-major. Check the format. The manual
allows indices, while 0.289 expands indexed pixels using the adjusted
palette and also handles RGB32. The changed-frame path can swap the drawing
bitmap **before** the Lua hook. Thus the returned buffer can be older than
the displayed texture, with a different relationship on unchanged frames.
The exact offset is **UNVERIFIED**. Never assume a fixed one-frame delay
(`Manual/ref-devices.rst:345–352`, `Lua:1882–1893`,
`M/emu/screen.cpp:1493–1538,1783–1796`, `M/emu/video.cpp:219–227`).

Require a synthetic raster with frame numbers, alternating colors, repeated
frames and an input flash. Compare against the known sequence and a
software-rendered control run. Verify headless platform initialization,
orientation, crop and palette changes. A different renderer may restore
liveness, but cannot repair an incorrectly phased read. BGFX is a presentation
backend. `-aviwrite` records a file without a field request/acknowledgement
protocol (`CLI:1636–1652,2122–2151`). Reject vector, self-rendered, multi-view
or ambiguous captures until separately qualified. If timing cannot be proven,
use C or investigate a completed-raster export in a separately reviewed MAME
extension.

### Can stock Lua deliver PCM?

**Yes, as sampled device channels. There is no demonstrated per-video-frame
stereo pull API in 0.289.** The [core manual](https://docs.mamedev.org/luascript/ref-core.html)
lists `sound:get_samples()` as a binary stereo buffer
(`Manual/ref-core.rst:405–425`). The sound manager registration at
`Lua:2210–2227` lacks that method. Do not design around it.

* Enumerate `machine.sounds`, select speaker interfaces, enable their
  `hook` property and subscribe through `emu.register_sound_update`.
  The callback receives Lua tables by device tag, channel and sample.
  The source values are floats. Speaker hooks expose the speaker inputs
  at machine sample rate before host effects and output mapping. Other
  devices can have different stream rates. Discover channel topology,
  including mono and multi-speaker layouts. Mix only once and document the
  chosen channel matrix. This is different from the final audio device mix
  (`Lua:708–725,927,1490–1501,1698–1740`,
  `M/frontend/mame/mame.cpp:477–480`, `M/emu/speaker.cpp:60–73`,
  `M/emu/sound.cpp:998–1021,1035–1065,2682–2738`).
* `-sound none` disables device I/O while hardware continues. In this
  version the no-sound path bypasses output mapping and the effects worker.
  Stream updates and Lua hook delivery remain in the update path. Check
  actual nonempty, nonzero channel data on a known pulse before accepting
  the configuration. A dummy output module alone provides no IPC
  (`CLI:2988–2995`, `M/osd/modules/lib/osdobj_common.cpp:760–763`,
  `M/emu/sound.cpp:749–772,943–948,2551–2561,2672–2738`).
* The periodic stream timer runs at **50 Hz** (`M/emu/sound.h:398`,
  `M/emu/sound.cpp:772`). At 48 kHz, 20 ms nominally holds 960 sample
  frames, while 60 Hz video spans 800. A field can deliver no block.
  Accumulate actual counts, time of hook, rate and first sample index per
  channel. Validate continuity against a known origin and pulse. Pack
  bounded binary chunks, preserving raw evidence separately from any
  clipped stereo conversion. Never repeat the last block or pad each turn
  to a fixed number.
* For analysis at elapsed guest time `t`, delimit a span by consecutive
  cumulative counts `floor(t × sample_rate)` with exact rational arithmetic
  and a recorded sample origin. Wait for enough data in a separate analysis
  queue. A paused cut with an outstanding tail displays **pending**. It
  cannot demand a hidden extra turn. For listening, prebuffer both lanes
  equally, initially budgeting one sound update plus measured jitter. Verify
  startup delay and any residual sample offset. A gap invalidates the interval.
* `-wavwrite` and `sound:start_recording` are useful for offline checks.
  The writer uses file positions and seeks back to patch lengths on close.
  A FIFO might carry sequential bytes on some systems, with buffering,
  backpressure and an invalid final header. It has no cut markers. Treat
  that route as experimental. If a target lacks hooks or table conversion
  is too expensive, prefer C or propose an upstream bulk PCM callback with
  rate, channel order and first sample index. A native OSD sink or shared
  memory extension has its own build and licensing cost
  (`CLI:1654–1667`, `Lua:2210–2217`,
  `M/emu/sound.cpp:2735–2738`, `M/lib/util/wavwrite.cpp:24–45,88–115`).

### State is optional

`machine:save(filename)` and `:load(filename)` schedule file operations,
replace a pending operation and resume execution. A private slot, pre-save
notification or file appearing is insufficient proof of an atomic cut.
Wait for completion, including post-load and restored time, outside the
parked callback. The loop must regain control for scheduled work to finish.
The tag also binds `buffer_save` and `buffer_load` directly. They can fail
around unsynchronized work and anonymous timers. Treat both as experiments
(`Manual/ref-core.rst:212–224`, `Lua:885–886,1423–1458`,
`M/emu/machine.cpp:411–425,665–676,702–713,945–989`).

Qualify by driver, build and exact configuration. Check that saving never
advances execution, restore at the same cut, repeat the input suffix and
compare event, pixel and PCM evidence. Inject failed loads and failed
rollback. Do not present an arbitrary opaque file as a portable state.

## C · A reusable libretro child process

A proposed `top-libretro-worker` owns one trusted library per child and
runs the existing host on its owning thread. The desktop proxy uses the
same field, capability and failure contract as B. Keep metadata probing
that executes library code inside the worker. Static catalog parsing can
remain in the parent. The worker negotiates content, environment options,
ports and callbacks, then latches inputs locally, calls `retro_run` once,
copies callback data and publishes one response. Never round-trip an
individual input query or sample. Old callbacks and borrowed buffers must
expire before a slot is reused. Return owned copies of approved RAM ranges.

Begin with framed pipes. If measurements justify it, pass private shared
memory handles at launch. Use bounded video and PCM slots with generation,
sequence, format, length and an explicit publish/read/release handshake.
Validate every offset and count, never map child pointers, and prevent slot
reuse while borrowed. Keep state transfers separate. On a stalled or dead
worker mark the comparison interrupted and release only that child's resources.
Restart into a fresh generation and a declared alignment point. No silent
continuation of an interrupted pair. A process contains many failures but
does not sandbox file access. Restrict inherited handles, paths, network
access and resources using available OS facilities.

One worker per image allows two independent MAME instances and keeps the
v1 per-process limit. Give each a distinct save tree. Batch callbacks,
null first pictures, optional state, memory limitations and fork lag are
identical to A. SHM does not remove any of those constraints. Stock Lua
exposes file operations in the examined interface, with no documented
general shared-memory mapping primitive. A relay after a socket still pays
for that socket. Do not promise zero-copy Lua.

### Transfer and latency budget

Calculated payload only, one 32-bit raster per turn, no stride padding,
one direction. MiB means 1,048,576 bytes. The last column illustrates the
cost at a hypothetical effective copy throughput of 10 GB/s. No throughput
has been measured here.

| Example raster | Rate used | Bytes per field | MiB/s | One copy at 10 GB/s |
|---|---:|---:|---:|---:|
| 320 × 224 | 59.1856 | 286,720 | 16.18 | 29 µs |
| 384 × 224 | 59.6374 | 344,064 | 19.57 | 34 µs |
| 416 × 224 | 60 | 372,736 | 21.33 | 37 µs |
| 640 × 480 | 60 | 1,228,800 | 70.31 | 123 µs |

Stereo at 48 kHz adds 192,000 bytes/s for signed 16-bit samples or 384,000
for float32. B also creates about 96,000 Lua sample entries/s for two
channels and materializes a pixel string. A already copies into host storage.
A has no process crossing. B and C each need a command and response per
field. Pipes add kernel transfers, scheduling and framing. C can write
directly into agreed slots from callbacks after a host adaptation. The
existing host will otherwise incur a further copy. Two extra full copies at
384 × 224 would cost about 69 µs at the assumed speed. Lua allocation,
palette conversion, garbage collection, IPC wakeups and emulation are
additional. A 1 ms round trip alone consumes 6% of a 60 Hz field.

Measure end-to-end p50, p95 and p99 on identical workloads, plus callback,
copy, packing, transfer, decode, diff, queue depth, missed deadlines and
audio underruns separately. At 60 Hz the serial budget for **both** turns
and overhead averages 16.67 ms. Compare A, B and C at the same resolutions
with and without diff. Prefer pipes if sustained play fits. If over budget,
report reduced speed, throttle presentation work and preserve guest order.

## One live Workbench

### Clock, stepping and visual diff

ADR-0040 calls the bench native only and says the libretro ABI cannot
express the bench (`ADR-0040:560–589`). Keep the bench in the native host.
A foreign participant is a scope decision. Require an accepted amendment
before enabling it in the desktop. No bench is exported as a libretro core.
Law revision 1 is active. The unequal-clock **cable** design in §9 is
unimplemented and irrelevant to two unlinked seats
(`ADR-0040:177–213,918–935`, `W/identity.rs:16–40`).

* Keep the native grid. A/C already use one tick per completed hosted run,
  advancing the frame index only on a completed non-speculative run.
  `positive_ratio` represents the reported binary floating-point rate
  exactly when representable. It cannot recover an oscillator from a rounded
  value. Use `ticks_per_second_ratio`, never the integer shortcut
  (`R/libretro.rs:300–350`, `H/ffi.rs:449–475,496–510`).
* For B, once a fixed period of P attoseconds has been validated against
  successive guest timestamps, use a field counter with reduced rate
  10¹⁸/P. Keep seconds and fractional attoseconds separate or subtract in
  checked wide integers. A flat unsigned 64-bit attosecond counter lasts
  only about 18.45 seconds. The configured interval may differ from the
  current interval. Check it on each response. For all adapters freeze the
  grid at power-on and stop on a changed rate. Re-form with explicit new
  identity and origin if needed. No mid-run substitution of 60 Hz
  (`Manual/ref-devices.rst:421–427`, `W/seat.rs:114–119`,
  `R/bench/compare.rs:250–257`). The headless check needs a live equivalent.
  The ordinary turn checks progress on the original grid, so a changing
  reported rate can go unnoticed. Compare the rate to the power-on value
  before committing output and fault the reference on mismatch
  (`W/bench.rs:1034–1059`, `R/bench/seat.rs:368–406`,
  `R/bench/stage.rs:614–665`).
* Use the existing anchor, configured phase and `Instant` arithmetic. The
  next turn goes to the least start instant, ties to the lower index.
  One unlinked turn advances one field. A due event reaches the first
  eligible edge at or after its instant. Integer comparisons use 192-bit
  products. Host clocks may pace or detect a failed worker, never decide
  order. Keep speculative turns, cable ends, early starts and run-ahead
  disabled for the reference (`W/instant.rs:15–80,104–212`,
  `W/bench.rs:430–491,1063–1167`, `ADR-0040:256–290,633–658`).

| Example model | Field rate | Consequence of assuming 60 fields per second |
|---|---:|---|
| Neo Geo, `crates/top-neogeo/src/board.rs:39–46` | 15,625/264 ≈ 59.1856 Hz | Nearly 49 extra fields in one minute |
| CPS-1, `docs/research/cps1/README.md:69–82` | 15,625/262 ≈ 59.6374 Hz | Nearly 22 extra fields in one minute |
| System 32, `crates/top-arcade-system32/src/lib.rs:79–81`, `M/mame/sega/segas32.cpp:2288,2599–2605` | 60 Hz nominal | Zero nominal count error, still check boot phase |

These are model examples, never a lookup table overriding a seat's report.

**Expose two different comparisons.** Live time mode uses ordinary turns.
For a paired time step, set the target to the next completed native field's
end instant and take ordinary turns until the reference also reaches or
passes it. If already there, reuse its timestamped evidence. Report both
end instants, signed skew, repeated/skipped comparison indices and any
input differences. A held or failed seat cannot satisfy this operation.
Keep one-turn Step distinct. In an explicit equal-field mode reuse the
headless two-turn hold/release method and one frozen input sample per pair.
Report elapsed guest drift and any anchor shifts. Equal ordinal does not
guarantee equal time.

Let the user mark corresponding boot or scene edges, hold either side and
advance a single side while paused. H1–H7 govern releases, neutralization
and re-anchoring. A single-side advance holds the other, takes a turn and
releases it. Never hunt for a better visual match or adjust guest speed
to hide a disagreement (`ADR-0040:475–531`, `W/bench.rs:692–751`).

Observe completed turns before `SeatPort` flush, queue clearing and log
discard (`R/bench/port.rs:74–96,154–182`, `R/bench/stage.rs:622–665`).
Carry sequence, generation, turn, cut, screen, field parity, accepted input,
raw geometry and optional picture digest. Resolve deferred native output
before comparison. Normalize pitch, pixel packing and byte order to the
existing RGB representation. Show raw dimensions first. Make visible crop,
rotation, interlace policy and masks explicit, versioned transforms. Use
no CRT filter, artwork, interpolation or aspect scaling in raw diff.
Report missing/ambiguous frames or unequal geometry separately from a pixel
mismatch. Show first differing coordinate, count, maximum channel error
and a heatmap with a zero-tolerance default. Keep a bounded pair ring.
Pause at a cut on an overrun in lossless mode. Latest-frame presentation
can drop display work without altering the evidence.

### One controller and two audio channels

Use `Route::Mirror` for player 1 to both seats' first ports, `Seat` for
focus and an empty mirror to disconnect. `Mapped` rebinds one destination.
It cannot encode two different maps in one mirror. Reject contested ports.
The live driver already routes host players through each seat's declared
devices. It polls once per distinct start instant and can deliver direct
events. Unequal field starts can see different samples. Log the accepted
events and source sample identifiers, including refusals. Preserve short
presses and accumulate relative motion separately per destination
(`W/router.rs:14–68,110–158`, `W/bench.rs:1122–1167`,
`R/bench/stage.rs:137–146`, `R/bench/input.rs:240–254,373–421,751–775`,
`ADR-0065:472–484`, `ADR-0067:495–514`).

| Physical action | Native delivery | B | A/C |
|---|---|---|---|
| D-pad and face buttons | Declared player directions and actions or console pad | Corresponding player and button fields | Per-system RetroPad binding validated against descriptors |
| Coin, start, service | Cabinet switches and start contacts on the console path | Distinct slot, player and service fields | Verify Select/Start or remap explicitly. Reserve core menu combinations. Refuse missing service binding. |
| Steering and pedals | Declared 0–255 axes, wheel resting at 128 and pedals at zero | Scale to each enabled analog field and its neutral | Calibrated stick/trigger adapter, unavailable until verified |
| Console and keyboard | Console-specific port layout and key sets | Selected machine's pad or matrix fields | Pad map or negotiated keyboard callback, refuse polling-only layouts without support |

Native examples are in `crates/top-session/src/arcade/devices.rs:18–39,62–105`
and `crates/top-session/src/arcade/mod.rs:372–424`. Releasing a route,
losing focus, holding or disconnecting must never leave a stuck coin, axis
or key. Respect held-seat input suppression and required release events.
Typing follows player 1's selected destinations. Test two simultaneous
presses, a one-sample coin edge, held start, disconnect and reassignment.

**Cabinet release gap.** The current port release excludes the console
path. Console release clears key sets only. Arcade coin, start and service
are device actions there. When a route changes while a seat waits, no
subsequent poll can be assumed to neutralize them. Release the departing
player's actions at the cut, preserve other players' holds and test both
seats before enabling arcade mirroring (`W/bench.rs:599–637`,
`R/bench/seat.rs:275–305,347–366`,
`crates/top-session/src/arcade/mod.rs:402–416,682–685`).

Use the existing mixer and set the comparison preset to `Balance::SPLIT`.
At center, mono TopEmu goes left and mono MAME right. At either extreme
the selected side gets both stereo channels. The intermediate matrix
widens and fades with five-millisecond gain ramps. The mixer resamples
each lane separately, accounts for family gain, drains held audio and
uses a tenth-second slack rule for a lagging lane. Monitor that fallback
explicitly. It must not be interpreted as measured silence
(`ADR-0040:568–583`, `R/audio/mixer.rs:13–75,149–243,287–340`).
Flush on timeline jumps. Record original per-channel rates, counts, taps
and latency before gain, resampling, pan or device drift correction.
Compare aligned windows of duration and mean absolute levels first. Offer
waveform error only after declaring a common rate, filter and group delay.
The current envelope deliberately does not test waveform equality
(`R/bench/compare/output.rs:61–125`, `R/bench/compare/tests.rs:228–257`).

### Identity, files and integrity

1. **Non-canonical from creation.** Label the comparison and its derivatives
   as containing a foreign reference. Explicitly refuse Hardcore, Ranked,
   Verify and RetroAchievements Hardcore at launch and dispatch. No
   achievement hook, submissions or account data. Never upgrade a run on
   detach. Require a clean eligible native restart. ADR-0040 already refuses
   claims on a locked multi-seat bench. Extend this safeguard to any
   reference session, even alone. A blank integrity report or the core's
   achievement flag cannot grant eligibility (`ADR-0040:464–473`,
   `ADR-0006:435–447`, `ADR-0022:135–155`, `H/eligibility.rs:51–68`,
   `R/bench/seat.rs:107–113`, `R/bench/mod.rs:26–36`).
2. **Identity cannot attest determinism.** I4 includes law revision,
   ordered seat identities, rates, domains, configured phases and cables.
   Routes and anchors are restorable logged state. Balance and layout are
   preset data. For an unrecorded seat the runtime falls back to supplied
   media and options with a law based on name and epoch or version. Keep
   a separate run manifest with executable/core and plugin digests,
   protocol, driver, all resolved media/firmware and storage digests,
   options, DIP and control profiles, clock source, startup cuts and
   transforms. No names or path hashes as proof of equal media
   (`ADR-0040:533–558`, `W/identity.rs:16–40,125–140`,
   `R/bench/seat.rs:50–90`, `W/manifest.rs:38–90`).
3. **No reference TOPM recording in v1.** A missing manifest or state hash
   prevents normal recording. Do not invent a replay law. Use a diagnostic
   comparison log with explicit non-canonical status. The existing taint
   records label changes absent from the log. They do not automatically
   identify a foreign seat. A future movie extension must carry the
   reference designation from the start, refuse claims, preserve all
   existing wire meanings and keep native verification separate. Anchor
   checks can skip a tainted seat, and verification rejects taint
   (`W/seat.rs:120–132`, `R/session.rs:283–306`, `W/log.rs:53–65,92–96`,
   `W/player.rs:178–201`, `R/movie/verify.rs:76–90`,
   `ADR-0042:945–959`).
4. **Replay a native stimulus, with limits.** The current headless reader
   prevalidates a bound native power-on movie, law, seat, digests and
   complete log. Only untimed pad changes on ports 0 and 1 are accepted.
   It can stop at first divergence. This cannot replay arbitrary arcade
   device events. Roll rows are turns, pad columns are partial evidence,
   and state/output anchors require a genuine producer. Extend the
   diagnostic reader for explicit supported events before promising
   arcade replay (`R/bench/compare.rs:302–363`, `W/movie.rs:311–388`,
   `W/roll.rs:2–24,303–325`, `W/evidence.rs:22–78`).
5. **No partial restores.** A hosted user load restores core bytes without
   restoring the wrapper's frame index, whereas the rewind path explicitly
   sets that index. Bench restore checks the returned cut. Qualifying raw
   serialization alone leaves this gap. A future adapter image must include
   the cut, input latches, pending samples, sample counters and any duplicate
   picture dependency. Verify all seats can checkpoint without movement,
   validate before applying, roll all back on failure, and stop permanently
   on failed recovery. History is all-seat or disabled
   (`R/libretro.rs:309–335,400–423,466–496`,
   `R/session.rs:1094–1129`, `W/bench.rs:815–891,985–999`,
   `W/bench/cut.rs:42–85`, `R/bench/history.rs:2–12`).

   Two adapter details affect that decision. The hosted checkpoint path
   uses `StateContext::File`. A same-instance-only rollback needs a separate
   internal path. Also, `History::keep` counts a successful capture call
   even when it returns `None`. A hosted core still initializing may have
   saved nothing. Distinguish that case from a synchronous capture that
   needs no background work. Enable history only after proving an actual
   recoverable cut on every lane (`R/bench/seat.rs:409–427`,
   `R/session.rs:580–588,1098–1127`, `R/libretro.rs:404–423,466–482`,
   `R/bench/history.rs:243–289`).

### Desktop flow and media matching

1. Offer **Compare with MAME** from the native game or library and **Add
   reference** in the second pane. Show the selected executable or worker,
   build, driver, readiness of video/audio/controls/state and the explicit
   integrity refusal. Reuse the picker without writing a global file
   association. Require a trusted user-selected binary.
2. Start from TopEmu's resolved set, including the selected clone in a
   merged archive (`R/family/arcade.rs:141–175,203–254,302–324,349–383`).
   Match the short name as a candidate, then verify constituent sizes and
   hashes, parent/device ROMs, BIOS revision, region, CHDs and relevant
   samples against that executable's `-listxml` and `-verifyroms` results.
   For consoles select the system, slot, software list, item and part via
   `-listmedia`, `-listsoftware` and `-verifysoftware`, or compare the raw
   mounted image by hash. Pin `-rompath`, BIOS, firmware and boot mode
   (`CLI:213–222,422–442,566–633,1172–1184,3972–3983`). A parent ZIP hash
   alone cannot identify a clone. Verify LR against its own set version.
   On ambiguity show candidates and missing/mismatched parts. Never download,
   guess by title or silently select another revision.
3. Share only immutable reads. Isolate both writable namespaces, including
   NVRAM, save RAM, EEPROM, memory cards, disk diffs, options and slots.
   Use pristine or explicitly matched storage. Keep ordinary duplicate-game
   guards outside this specific read-only comparison. Preserve the original
   session until preflight succeeds. Offer a deliberate synchronized cold
   restart as the default. Never translate native state bytes into MAME.
   If a native session is retained, rejoin only the named native seat and
   show the initial phase difference. Respect the rejoin barrier, including
   dimmed controls, paused failure and no commands queued through it
   (`ADR-0040:591–612`).
4. Form both seats before power-on, paused. Show native left, reference
   right, mirrored controls, split sound, per-seat cut and field, skew,
   alignment markers, one-turn and pair stepping, hold, advance-only and
   raw diff. Make unavailable capabilities visible with a reason. On Leave
   close the reference and discard only its private temporary data. Restore
   the native workflow without importing foreign files or claiming an
   aligned continuation after a fault.

## Licensing and clean-room boundary

TopEmu declares MPL-2.0 (`Cargo.toml:35`). [MAME as a whole](https://www.mamedev.org/legal.html)
and the [LR fork](https://github.com/libretro/mame/blob/cc989eb6a2682f4f49ed968cfe24176714c933bf/README.md#L91-L104)
use GPL-2.0-or-later with mixed component licenses. This is a conservative
engineering assessment. Distribution requires a review of the particular
artifacts and relationship between programs.

* A dynamically loads the core and exchanges calls and buffers in one
  address space. A user arranging a private installation differs from
  distributing a combined product. Dynamic loading alone grants no
  licensing exemption.
* B leaves the stock executable user-supplied. Keep the desktop protocol
  independently specified, coarse and limited to inputs, raster, audio,
  public observations and opaque files. The plugin runs inside MAME.
  Review its license and any packaging or upstream contribution separately.
* C moves dynamic loading into the worker. It improves crash containment
  and separates the desktop, while the worker/core relationship still
  needs review. Neither sockets nor shared memory settle whether components
  form a combined work. Avoid shared internal object layouts.
* No bundled core, executable, downloader or store rollout. Obtain review
  before shipping a plugin, worker/core combination or modified MAME.
  Review MPL secondary-license eligibility and applicable GPL source and
  notice obligations for each distributed artifact. See `ADR-0006:599–608`,
  [Mozilla MPL FAQ Q14](https://www.mozilla.org/en-US/MPL/2.0/FAQ/#mpl-and-lgpl),
  [GNU on plugins](https://www.gnu.org/licenses/gpl-faq.html#GPLPlugins)
  and [aggregation](https://www.gnu.org/licenses/gpl-faq.html#MereAggregation).

Write the protocol, adapter, fixtures and tests independently from the
behavioral spec. No imported implementation, driver tables or comments.
Keep ROMs, BIOS, CHDs, captured pixels, sound, state blobs and memory dumps
local. Share only permitted metadata, hashes and measurements. A divergence
is evidence to investigate under the family's reference policy.

## Proposed ADR and milestones

**Candidate ADR-0079 — External reference seats on a native bench.**
0077 and 0078 exist. Recheck main, reservations and open PRs when filing
(`ADR/README.md:23–48,51–62`). This dossier reserves no number and grants
no policy exception. Amend ADR-0040 §§2.4, 2.9–2.12 and clarify ADR-0006
§2 and ADR-0042's recording boundary. Decide which capabilities an
observation-only seat may decline, its explicit failure path, the stable
grid, analysis log, trust model and supported platforms. Preserve I1–I6
for canonical benches. Keep reference playback outside canonical replay.

| Stage | Deliverable | Exit condition |
|---|---|---|
| 0 · Decide | ADR, distribution review and independently written synthetic test plan | Explicit reference-only scope, no new kernel dependency or file-format commitments |
| 1 · Prove B and baseline A | On a permitted host, run a numbered raster, input echo and known audio pulse on a pinned stock build. Record the headless SDL video driver. Qualify Windows transport separately. Compare with a trusted software LR build where supported. | 10,000 credits per profile with no missing, double or unrequested progress. Verify first picture, unchanged frames, input impulse phase, pause, reset, channel ordering and cumulative PCM counts. Test B on idle, disconnect, crash, timeout and malformed messages. Publish build hashes and timing percentiles. |
| 2 · Choose transport | Keep B if all three signals qualify. Otherwise bring up C and replay the same fixture through A and C. | Same callback evidence in A/C under identical settings. No parent stall after child crash, timeout, malformed length or stale generation. Two workers have separate storage. If neither qualifies, withhold that profile. |
| 3 · Live bench | Cold-start a verified native/reference pair, support one routed controller, balance and paired evidence | Demonstrate Neo Geo, CPS-1 and System 32 timing cases plus a console pad. Check held releases, unequal rates, no channel leakage, first divergence, no writable overlap and explicit refusal of claims and unsupported states. |
| 4 · Inspection and optional recovery | Add read-only mappings, diagnostic stimulus replay and independently qualified checkpoint paths | Sampling leaves a control run unchanged. Repeat a suffix after restore at the identical cut. Inject refusal and rollback failure. Keep any failing feature disabled. |

The first result worth shipping is a pair whose pictures, controller events
and sound can be traced to named cuts. State interoperability and cycle-level
debugger lockstep are outside that first release.
