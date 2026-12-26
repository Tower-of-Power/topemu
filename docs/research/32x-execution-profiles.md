<!-- SPDX-License-Identifier: MPL-2.0 -->
# 32X and 32X CD execution profiles

The [model](../VISION.md) is the comparison point for every
[fast path](../process/FAST-PATHS.md). A profile chooses the machine at
launch. The kernel's `Play` and `Inspect` policies drive it. In particular,
`TableKind::Fast` is a resource table already used by Play. It cannot
identify a third machine.

## What runs today

| System | Exact reference | Existing Play |
| --- | --- | --- |
| `sega.32x` | Cold global Exact. The serial MD and SH islands resolve shared requests in bus order. | On an eligible cold boot, Main waits while the master and slave take turns. Otherwise the serial driver runs. |
| `sega.32xcd` | The joint serial frontier resolves Main, Sub and device edges before the serial adapter window. | CD line slices enclose cooperative adapter windows. Disc boot and cartridge boot with CD use the CD schedule. |

**Cartridge guard.** Require contract B/3, unwired SCI, firmware boot
(including PRO), no development peer profile, strict mode off and a
non-global table on first entry. The synthetic endpoints have their own
serial dispatch. Exact and Audit are global. The opt-in peer board has
its own serial schedule and saved turns. Attaching a debugger to an
already running cooperative board keeps that board. Reproduce on Exact
from cold power with the same inputs and compatible options.
HACK-0027 and Play-only PRO devices have separate admission checks.

**Accepted cadence.** [ADR-0012](../adr/0012-32x-composition-amendments.md)
adopts ares interpreter granularity. Each SH checks the peer after 10 SH
clocks and Main after 50, at charge endpoints. Main offers catch-up at
the first eligible bus wait once 14 Main clocks have elapsed. A blocked
bus can defer that offer. COMM reads and writes, RV retries and blocked
palette accesses force service independently. CD uses **10 Main clocks**
and binds its own profile before execution. Strict CD Play is refused.
Cartridge qualification cannot establish CD timing.

**Qualification gap.** The same authored cartridge records the following
guest results. The difference is observable even without a debugger.

| Observation | Serial | Cooperative |
| --- | --- | --- |
| Successful simultaneous SH-2 `TAS.B` attempts | Two | One |
| Free-running counter deltas for hot / direct SDRAM reads | 23 / 67 | 23 / 23 |

These are emulator results. The lock on hardware remains
[U-0599](../unknowns/U-0599-32x-sh-pair-tas-bus-lock.md).
The Accepted decision covers the cadence. The differing lock and memory
rules are Approximate relative to the serial model. Preserve the legacy
board for replay. Before declaring Play under ADR-0076, resolve those
differences or reserve the differing rules for Fast and describe them in
its help. Neither system has a selectable Fast profile here.

**Draw-page contention.** Both cooperative boards also drop a Main
draw-page write while autofill is busy. The serial model accepts the
write with MD ownership and reports `VdpTiming`. This is Approximate.
In the original video fixture, filling line-table words `$00–$DF` before
writing pixel word `$100` left only MD winners on CD Play. The mux tests
now seed that disjoint word first so both sources contribute. Hardware
collisions remain [U-0050](../unknowns/U-0050-x32-framebuffer-access-fen-pen.md)
and [U-0055](../unknowns/U-0055-x32-vdp-internals-framebuffer-timing.md).

## Proved Play path on both boards

The existing decoder already renders a full 320-dot MARS row. The
remaining work in `Capture::compose_into` is to match each MD dot to a
MARS timestamp. On cooperative Play, `Rows::blend_line` can match the
entire row once. A single captured MARS span must contain all 320 dots
inside one MD span on the same aligned H40 grid. The MD span may include
border dots but cannot overlap another MARS span. The two paths apply
the same transparency rule and `mars_wins` decision.

Visible changes flush capture before mutation. A split row, a grid
change or missing source data keeps the timestamp walk. Serial Exact
always walks. `System::set_32x_line_batching(false)` forces the walk on
the same Play board at the next cut. This switch affects only delivery
of already captured video. It has no saved representation.

The core differentials `whole_line_mux_matches_dots_in_every_bitmap_mode`
and `split_rows_and_grid_changes_resume_the_dot_walk` cover priority,
through, MD transparency, bitmap modes, shift, wrap, a mid-row palette
write and transitions back to whole rows. The session tests
`cartridge_line_batching_replays_port_movies_both_ways` and
`cd_line_batching_replays_port_movies_both_ways` reverse the switch on
File restore and replay a recorded port change. They compare cuts,
state bytes, native layer spans and pixels, composite and stereo PCM.
This proof holds the board fixed. It cannot qualify the differing
schedules above.

## Candidates and proof obligations

| Target | Guard and fallback | Evidence required |
| --- | --- | --- |
| Proved Play, polling | Advance only complete iterations whose reads and effects can be reproduced. Bound COMM and SDRAM by every writer including aliases and DMA, blank status by the next raster edge. Stop at the earliest possible wake, interrupt, timer, reset, observer or cut. Run the ordinary steps on uncertainty or a tie. | Compare registers, flags, retirements, bus events, time and pending work at cuts before, on and after a wake. Sleeping CPUs can still have active DMA. |
| Proved Play, SH-2 decode | Reuse only decoding. Validate PC, instruction bytes, delay-slot context and cache mapping. Preserve fetches, tag updates, fills, waits and exceptions. Invalidate on writes, remaps or restore. Fall back to the interpreter on any mismatch. | Compare self-modifying code, cache-through aliases, IRQ entry, eviction, DMA and split instructions. Keep derived entries out of saves. |
| Approximate Fast, wider turns | At most one scanline between checks could delay peer visibility. Bound the window before COMM, RV, DREQ, IRQ, DMA, ownership or an unresolved shared request. Resume model arbitration before that effect. | Measure the gain and maximum delay. Exercise simultaneous contenders and every forced exit. |
| Approximate Fast, SDRAM | A reduced contention charge could complete a transfer earlier. Preserve locked and contested accesses in the model and reject uncertain routes before grant. | Bound the advance and compare timer, DMA and alias witnesses. Never reduce guest clock rate or CPU budget. |
| Fast video | A coarse batch must split on mid-line changes. If every dot agrees, qualify it as Proved. A different sampling edge needs an explicit bound and a model fallback before an unsafe span. | Measure gain and any displaced dots. A missed write is a failed guard. |

## Identity and release checks

The current cartridge fingerprint binds the available schedule and its
`cooperative/3` parameters. The active bit and pending work live in the
saved board. The grid cartridge uses SERX v23 and the combined board uses
v24. CD also binds its selected profile. Keep those meanings intact.

Under ADR-0076, start in Exact and expose only qualified choices per system.
Bind the effective schedule, parameters and any consulted data to states,
movies and peer handshakes before running. A different schedule needs a
distinct identity and cold restart. Only the host may suggest a lighter
choice, subject to consent and integrity locks.

Compare guest signatures across Accepted schedules and saved state within
each schedule. For a Proved switch, hold the board fixed and compare
every cut, event, continuation, state byte, audio sample and video span.
Save at uneven cuts with work pending, load with the switch reversed and
replay recordings both ways. Test all switches together and disabled.
No title, host clock or learned hint supplies a guest result.

## Evidence

Source locations at `5d041a182` (high confidence for implementation,
single-source for the reference-emulator cadence).

- Cartridge selection and dispatch in `crates/top-core/src/x32/mod.rs:2085-2159`
  and `x32/driver.rs:561-596`. Timing and identity in `x32/cooperative.rs:17-40,137-148`,
  `x32/file.rs:81-83,436-444` and `crates/top-sh7604/src/play.rs:283-296,830-849`.
- [Peer fixture](../../testroms/x32/peer/README.md) and
  `crates/top-core/tests/support/x32_serial.rs:4640-4658`. The new
  `cartridge_comm_round_trip_matches_serial` and
  `cartridge_schedule_survives_policy_and_restore` require no external media.
- CD composition and admission in `crates/top-core/src/x32cd/driver.rs:24-103`
  and `x32cd/mod.rs:1135-1147,1237-1256,1716-1724`. Session dispatch in
  `crates/top-session/src/mars.rs:629-651` and `x32cd.rs:254-279`.
- Raster capture and decode in `crates/top-core/src/x32/video/scanout.rs:217-247,294-357`.
- At `3924b762e`, compare `crates/top-core/src/x32/video.rs:1193-1229,1251-1264`
  with `crates/top-session/src/x32_video.rs:633-653` and the
  [CD Play fixture result](https://github.com/Tower-of-Power/topemu/actions/runs/51932952506/job/160572661995).
  High confidence for the emulator behaviour only.
