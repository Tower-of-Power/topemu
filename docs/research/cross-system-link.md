<!-- SPDX-License-Identifier: MPL-2.0 -->
# Cross-system link sessions

[Issue #1199](https://github.com/Tower-of-Power/topemu/issues/1199) ·
Research of 2026-12-25, implementation audit at `7e1f158d5` on 2026-12-26.

**Two independent consoles take two seats on one locked bench.** The bench
orders their work and owns the cable. Each machine keeps its own clock,
software, saves and outputs. A controller plugged into a machine and a second
machine plugged into that same socket have different state and timing needs.

[ADR-0040 §9](../adr/0040-multi-machine-bench.md#9-law-revision-2-accepted-design-not-implemented)
accepted this design in [#4389](https://github.com/Tower-of-Power/topemu/pull/4389).
Law revision 1 still runs. It can compare unrelated machines, but refuses a
cable between different rates or phases. Neither live pair below is playable
on the bench. Implementation waits for the guardian to schedule a first
consumer (§9.3). This note maps the decision to the code and gives test cases.

## 1. What crosses each connector

Hardware confidence follows [the clean-room policy](../process/CLEAN-ROOM.md).
The evidence below comes from the cited research and device specifications.
The timing examples are calculations. No hardware was measured or game media
used for this audit.

### Neo Geo Pocket Color and Dreamcast · NEOP-22020

The Pocket Ext. connector leads to the **rear Dreamcast serial jack**.
The controller-port description in #1199 would route the traffic to Maple.
A builder reused the retail plug for a working serial adapter and found line
drivers in the cable box (`single-source`, Comstedt [C1] in the
[cable study](ngp-dreamcast-link.md)). The [Dreamcast plan](dc/plan.md)
D19 assigns that jack to SH7750 SCIF. The memory card required for the
transfers in the Pocket manual (`official`, [M1] in the cable study) remains
on the Dreamcast side. Maple carries none of this serial exchange.

- **Pocket.** SNK specifies asynchronous 19,200 bit/s, 8N1 with RTS/CTS
  (`official`, SNK serial manual [S2] in the cable study). Neither end
  supplies a shared clock. A start bit, eight data bits low bit first and a
  stop bit take about 520.83 µs. At the model's nominal rate each bit takes
  320 master cycles or 640 reference ticks. High CTS can stall the next frame.
  Expose TX/RX, RTS (`$B2.0`), CTS and sense (`$B1.2`) below the BIOS so
  direct register users see the same peer. See
  `crates/top-core/src/ngp/mcu.rs:277-297,388` and
  `crates/top-core/src/ngp/mod.rs:78-79,163-165`.
- **Dreamcast.** The SCIF spec gives `32 × 4^n × (N + 1)` module clocks per
  internally clocked bit (`official`, Renesas SH7750 manual ch. 16 via
  `crates/top-sh7750/src/scif.rs:6-13,41-43,49-59`). With the model's
  49.875 MHz module clock, `n = 0` and `N = 80` give 2,592 clocks per bit,
  19,241.90 bit/s or +0.22% relative to the Pocket. Use this as a test
  setting. Retail divider, flow control and drift margin remain
  [U-3402](../unknowns/U-3402-ngp-dc-scif-gap-and-baud.md).
- **What the timing must preserve.** One emulated upload took about 270 ms
  and a pause inside a record could abort the read (`single-source`,
  capture [P1] in the cable study). Its delimited records belong to the
  guests. Never batch bytes at vblank, infer a timeout from total duration,
  parse unlocks or reuse the two-Pocket protocol. The board's provisional
  sense, gear coupling, pinout and possible inversion remain
  [U-1320](../unknowns/U-1320-ngp-inputs.md).

The SCIF model hands off a byte at the **start of its stop bit**. The Pocket
spec places ordinary 8N1 RX at the stop midpoint. Before choosing a packed
byte transport, trace start, CTS changes, stop, RX sample and interrupt on
both grids. Charging another full frame after SCIF hands off the byte would
count most of the serialization twice. If a byte loses observable timing,
expose earlier transitions and test against the pin model.

### Game Boy Advance and GameCube · DOL-011

The GameCube Serial Interface (SI) initiates a half-duplex transaction at
a controller port. Its bidirectional data line faces separate GBA EXT
`SI` input and `SO` output (pin roles per [U-3401](../unknowns/U-3401-dol011-circuit-and-si-timeout.md)
and the GBA specification below). Here `SI` on the handheld denotes a pin. In JOY
Bus mode (`RCNT[15:14] = 11`) the handheld is the device. Bytes travel most
significant bit first, words low byte first. The GBA contract drives `SC`
and `SD` low based on indirect evidence. Levels under load remain open.

| Host command | Host payload | GBA reply | GBA observation |
| --- | --- | --- | --- |
| `00` poll | None | `00 04`, status | No completion flag |
| `FF` reset | None | `00 04`, status | Latch `JOYCNT.0` |
| `14` read | None | Four TX bytes, status | Sample status before clearing `JOYSTAT.1`, latch `JOYCNT.2` |
| `15` write | Four RX bytes | Status | Commit RX, set `JOYSTAT.3` and latch `JOYCNT.1` |

Command semantics are `official` (Nintendo AGB-06-0001-002B6 pp. 153–154).
The repository specifies bit 6 as the IRQ enable for reset and completions
despite conflicting register prose. See the evidence and test vector in
`crates/top-gba/src/sio.rs:40-45,183-212,229-253`. Confirm IRQ edges, pulse
timing and status order under [U-2679](../unknowns/U-2679-gba-sio-uart-joybus.md).
The GameCube runs the host software. The GBA guest or BIOS prepares
`JOY_TRANS`, handles completion and drains `JOY_RECV`. The cable has no
access to guest memory.

For a **synthetic timing budget**, use the nominal Joybus pulse model in
[U-3401](../unknowns/U-3401-dol011-circuit-and-si-timeout.md)
(community [protocol description](https://n64brew.dev/wiki/Joybus_Protocol),
`consensus` for the nominal 4 µs cell only). A zero spends about 3 µs low
and a one about 1 µs low. Both read and write transfer **six bytes total**
(1 + 5 or 5 + 1). At 4 µs per bit the data alone takes 192 µs. With
illustrative 3 and 4 µs stops that becomes 199 µs before any turnaround gap.
This corrects the rough 180 µs estimate quoted in ADR-0040 §9.1. Either way
a field queue loses the order of many requests and replies. Neither the cell
width nor the stops establish propagation delay, the host timeout or the
retail circuit. Measure both ends and sweep reply delay as U-3401 proposes
before fixing the transport latency.

### Which systems share a link model?

[ADR-0041 D6](../adr/0041-pluggable-connections-mega-drive.md#25-determinism-rules)
allows a cable to reach an external connector on any unit. Each family
derives a stable, opaque connector name from that position. The bench never
follows a pointer into another machine.

| Case | Boundary and reuse |
| --- | --- |
| Two Pockets (#310) | Reuse the same SIO0 endpoint as #1194 with the appropriate cable and peer. |
| Two Game Boys (#818) | The fused pair uses one 2²⁴ Hz grid and a one-tick delay (`crates/top-core/src/gb/pair.rs:55-60,311-315,1509`). Keep it as a differential oracle during migration. Serial and infrared are separate cables. A printer is a peripheral. |
| GBA Normal and Multiplayer (#518) | `GbaLink` resolves signals repeatedly within one edge (`crates/top-core/src/gba/link.rs:545-590`). Keep it fused under ADR-0040 C8 and [U-3400](../unknowns/U-3400-gba-link-wire-latency.md). JOY Bus has its own command/reply timing to qualify. |
| Super Game Boy (#820) | One SNES seat contains the GB and ICD2. Pixels, JOYP packets, pad multiplexing, audio, divider and reset stay inside it. SGB1 divides the host clock. SGB2 has its own crystal and an external GB link socket. Only that socket can face another seat. |

For SGB the two device headers agree (`consensus`,
`crates/top-core/src/gb/sgb.rs:7-18,33-64` and
`crates/top-core/src/snes/chips/sgb.rs:7-27`). At the stock divider SGB2
runs at 4,194,304 T-cycles/s. Its future GB port must translate through the
containing machine's cut. A matching oscillator alone cannot establish
that two bench seats expose aligned grids. Divider and reset phase remain
[U-2073](../unknowns/U-2073-gb-sgb-icd2-clock-divider-and-reset-phase.md).

## 2. From one endpoint to two seats

A `System<C>` owns one machine at one cut
(`crates/top-core/src/exec.rs:3211-3216,3256-3259`). Its `run_until`
advances to an exclusive target. Save, load and hashing operate on that
machine (`crates/top-core/src/exec.rs:3344-3359,3628-3673`).
Keep that boundary. The runtime can put heterogeneous sessions behind its
common seat type. The bench pairs each seat index and connector with one
ordered end of a `Fitting`. A kernel-free cable model owns the wire state.
The runtime can wrap it as a `Cable`, as it does for the phone line
(`crates/top-runtime/src/bench/gb_phone.rs:20-76`). No family needs to
depend on its peer.

**One real seat and a black-box peer (#1194).** Exercise the Pocket against
a synthetic peer that observes timestamped TX and RTS and supplies RX and
CTS. Keep the same pin interface when the other machine arrives. There is
a limit to today's `CableEnd::Outside` that matters for this test.

- `BenchEvent::Outside` takes one value at a cut. Repeated writes to one end
  before the turn leave the last level. The next turn injects it at the
  component's run tick. An output addressed to an outside end is discarded
  (`crates/top-workbench/src/bench/linked.rs:267-289,336-346,577-582`).
- Test loopback by having a synthetic cable observe the drives in `settle`
  and schedule responses back to the seat with `deadline`. Save its pending
  response and handshake levels. Exercise the outside end separately for
  recorded stimuli. A live external bridge would still need an output sink
  and a way to represent every timed input if several arrive per slice.
  Do not collapse a byte stream into one level.
- Record every external input required for replay and disconnect the source
  during playback. An unrecorded end makes the bench non-replayable
  (`crates/top-workbench/src/identity.rs:44-59,106-118`,
  `crates/top-workbench/src/movie.rs:344-349`).

**Two live seats.** Fit two `CableEnd::Seat` ends at power-on. Each seat
delivers incoming values at their local timestamps and reports outgoing
changes in edge order. Derive wire traffic from execution during replay.
Logging those deliveries again as outside input would apply them twice.
The cable interprets the packed `u64` values. The bench only orders them.
Define the encoding and revision with each cable, including simultaneous
data and handshake changes (`crates/top-workbench/src/seat.rs:93-105`,
`crates/top-workbench/src/cable.rs:34-78`).

## 3. Ordering events across clocks

### 3.1 Exact time and legal cuts

A `top-time` timestamp pairs a domain with an edge. A machine can choose a
local integer grid that exactly represents its own oscillators. Extending
that least common multiple across the bench would give the Pocket and
Dreamcast **12,870,144,000,000 ticks/s**, exhausting a `u64` in 16.59 days.
Instead the bench compares exact rational seconds by 192-bit cross products.
For rate `n/d` and anchor `(a, k)`, edge `e` stands at
`((e - a) + k) × d/n` seconds. Convert a deadline by finding the first
destination edge at or after it. Never accumulate rounded deltas.
See `crates/top-time/src/lib.rs:118-125` and
`crates/top-workbench/src/instant.rs:32-60,151-219`.

| Synthetic pair from ADR-0040 §9.3 | Reference ticks/s | Reduced ratio |
| --- | --- | --- |
| Pocket / Dreamcast | 12,288,000 / 402,192,000,000 | 32 / 1,047,375 |
| GBA / GameCube test clock | 6,291,456,000 / 486,000,000 | 131,072 / 10,125 |

The second row uses 486 MHz as a fixture. A future GameCube family must
declare its actual reference grid. A GBA master cycle spans 375 ticks,
but every reference edge is a cut. A Dreamcast core cycle spans 2,016
ticks and the machine rounds targets **up** to that boundary
(`crates/top-time/src/lib.rs:789-802`, `crates/top-time/src/gba.rs:8-16,28-33,98-99`,
`crates/top-time/src/dc.rs:21-23,26-27`, `crates/top-machine-dc/src/run.rs:137-144`,
`crates/top-machine-dc/src/state.rs:437-445`).

A legal receive timestamp and a legal stopping point are separate questions.
`run_seat` rejects a cut beyond its goal and requires an exact match for
`Reached` (`crates/top-workbench/src/bench/linked.rs:611-670`). Before
mounting SCIF, prove that all requested stops are legal, including after a
hold. For example, a zero-phase cable grid at the module frequency gives
8,064 DC ticks per cable tick, an integral four core cycles. Test unaligned
bounds too. Refuse an unsupported fitting if normalization could run
through a possible arrival.

### 3.2 One component turn under the accepted law

1. Choose the least advanced running seat by exact instant, then index.
   Its entire connected component takes the turn. Sample host input once
   per distinct start instant. Resume an interrupted turn without sampling
   again (`crates/top-workbench/src/bench.rs:418-438,457-485,1122-1165`).
   The next cable slice bounds the turn, at most the shortest nominal field.
   A picture can finish anywhere inside it.
2. Each cable has its own fixed rate `r`, zero phase at bench power-on,
   slice and latency `L` in cable ticks. At fitting require
   `L / r >= 1 / min(seat rates)` by exact multiplication. At 49.875 MHz
   the Pocket requires at least five cable ticks just to pass that test.
   For serial use a justified bit or byte interval. The minimum alone says
   nothing about hardware latency.
3. Map each drive from its seat edge to an instant, then up to cable tick
   `c`. Gather all drives for that tick before settlement, keeping the last
   per end in source order. Settle once with any due cable deadline. Map
   `c + L` once to the first receiver edge at or after its instant. Queue
   that receiver edge. Order ties by `(instant, cable index, end index)`.
4. With `front` the earliest seat instant, bound progress by the earlier of
   the slice target and the instant of `first_tick(front) + L` on each
   relevant cable. Compare bounds as instants before projecting onto each
   seat. A **newly scheduled** arrival must be strictly beyond the receiver's
   already reached edge. Equality faults with `SeatFault::Cable`, even if
   the component minimum is earlier. Also guard the interval already given
   to a seat that yielded. An arrival queued earlier at the exclusive bound
   remains pending for the next interval.
5. Check every addition, projection and shift. A missing ceiling or overflow
   means `BenchError::Horizon`, `SeatFault::BadCut` during a turn or a
   power-on refusal. Never saturate a deadline. An absent `Cable::deadline`
   simply means no autonomous action is due.

**Worked synthetic drive.** With zero anchors, Pocket edge 1 maps to
`ceil(49,875,000 / 12,288,000) = 5` on a 49.875 MHz cable. Choose one
test SCIF bit, `L = 2,592`. Tick 2,597 arrives at DC edge
`2,597 × 8,064 = 20,942,208`. A receiver already there when the bench
discovers the drive must fault. With the drive known in time, splitting
immediately before delivery must yield one identical receive. Changing
`L` by one moves the arrival by 8,064 DC ticks in either direction.

**Fractional receiver edge.** On a synthetic 4 MHz cable, drive at
GameCube fixture edge 486 (1 µs). That is cable tick 4. With a one-cell
test delay of 16 ticks, the GBA receives at 5 µs rounded up to edge
`ceil(6,291,456,000 × 5 / 1,000,000) = 31,458`. Edge 31,457 is too early.
Repeat across many cells using absolute times to catch accumulated drift.

**Hold and release.** Hold the whole component while another runs. With
only the pair, pause the bench. Freeze the cable's elapsed run and deadlines.
After intervening turns, move each seat's bench anchor forward by its own
wait to the first tick at or after the running minimum, never backwards.
A hold with no intervening turn changes nothing. Preserve the mapping
between elapsed cable time and bench time across restore. Check the
sub-tick residual for each seat and refuse a release the cable cannot
tolerate. Revision 1 shifts every member by the same number of ticks
(`crates/top-workbench/src/bench.rs:672-738`).

## 4. One timeline for save, rewind and movies

**Identity.** Check the law revision and the ordered seats, including each
system, media, options, execution law, domain, reduced rate and configured
phase. Compare the ordered fittings by kind, revision, latency and ends,
including connector names and outside recording policy. Bind the new cable
rate so a different clock cannot play the same log. A different slice
requires a cable revision. The digest selects a slot namespace. Compare
the full identity before loading. Routes, moving anchors and holds are
restorable state. Layout, balance and host pacing are presentation.
If focus changes a route, log the route change.
See `crates/top-workbench/src/identity.rs:14-41,61-104,120-142`,
`crates/top-workbench/src/cable.rs:38-52` and
`crates/top-runtime/src/bench/slots.rs:13-35`.

**Save and load.** At a completed slice, store one bench file containing
the turn count, router, each seat's ordinary image and place, and the cable
records. A machine owns its UART shifter, FIFO and flags. The cable owns
its private protocol state, elapsed run, outside levels and pending arrivals.
Transient `LinkEnd` queues clear on restore. Rebuild them from undelivered
records exactly once. Keep durable saves separate per machine. Refuse a
single-seat import while cabled. A stop freezes the bench and leaves the
turn open until resumed. Refuse a save while interrupted or if any seat
cannot encode. Validate first, checkpoint both seats and cables, then load.
On failure roll back all of them. If recovery fails, the bench stays
`Broken` (`crates/top-workbench/src/bench.rs:748-751,800-838,847-923`).

The current `TOPB` v1 already stores seat anchors and cable records
(`crates/top-workbench/src/file.rs:8-32,68-101`). Revision 2 requires
`TOPB` v2 with explicit cable rate and power-on anchor, receiver-grid
arrivals and validation against the seats' exact instants. Check each
arrival against its destination and cut. Comparing raw edges across domains
or requiring identical tick counts would reject valid states. Append the
layout in `schemas/bench.lock` and retain v1 decoding. Decoding an old file
does not authorize replay under a different law.

**Rewind.** `BenchCut` already contains the cable records, router, clocks,
holds, turn and log position (`crates/top-workbench/src/bench/cut.rs:10-62`).
Runtime history pairs it with capture counts for the machine rings
(`crates/top-runtime/src/bench/history.rs:243-292,329-365`). Size and
space captures by the slice cadence where the runtime currently uses
field rate and field counters (`history.rs:142-158,178-195`). Require
captures at the **same completed slice** even when neither screen has
finished a field. Verify every capture exists before moving any seat.
Restore the cut and truncate the abandoned log, including records already
handed to the recorder. A failed rewind after movement can leave the bench
broken (`crates/top-workbench/src/bench/cut.rs:65-141`). A field-only ring
cannot promise this operation. Disable bench rewind until all seats can
capture at the required cuts.

**Movies.** Use [ADR-0042](../adr/0042-movie-container.md) and require a
bound manifest with one row per seat. Recompute the media, options and law
digests and check the initial durable images. A seat can have enough
identity for a save and still lack a recordable manifest
(`crates/top-runtime/src/bench/seat.rs:64-95`,
`crates/top-runtime/src/movie.rs:77-116,139-161`). Start from power-on
with the recorded routes, a complete bench file or its verified reference.
Replay accepted seat events and bench changes in log order at their recorded
turns, including holds, routes and outside inputs. Compare seat marks at
the same turn and record count. Tests must also compare the cable records
directly because the marks themselves describe seats.

`TOPM` v2 already exists independently of `TOPB` v2. Its binding sections
are manifest, start and input log. The manifest embeds the bench identity,
so a changed identity layout needs a new binding tag under the container
rules. Preserve existing tags and golden files. A new bench file version
alone cannot change the manifest reader
(`crates/top-workbench/src/movie.rs:7-67`,
`crates/top-workbench/src/manifest.rs:125-151`,
`crates/top-workbench/src/evidence.rs:20-39,59-67`, `schemas/bench.lock:1-6`).

**Run-ahead.** Refuse per-seat run-ahead and exclude cabled seats from early
starts. The speculative cable scheduler is a separate internal optimization.
It has to match lockstep at every cut. On rollback discard speculative
pictures, PCM, effects and save requests and rearm consumed stops. Host
timing cannot select the winner
(`crates/top-workbench/src/bench.rs:1083-1094`,
`crates/top-workbench/src/bench/linked.rs:429-492`,
`crates/top-runtime/src/bench/port.rs:154-184`).

## 5. Desktop and implementation sequence

Use the locked compare view for two pictures, each published as its own
fields complete. Keep the existing split audio and balance control. Show
each seat's instant and the selected connectors, activity and faults.
Offer compatible cables at power-on and reject a missing or occupied
connector. Start both machines together or restore a joint file. The
existing rejoin flow imports individual states and cannot be reused
unchanged for a cabled pair. Disable actions that would advance or load
only one end. See `apps/top-app/src/desktop/locked.rs:145-205,240-277,649-662,798-818`
and `crates/top-runtime/src/bench/mod.rs:234-279,447-482`.

Route player one to the console and player two to the handheld, or mirror
one player and map controls through each seat's declaration. When the
handheld acts as a controller, send its buttons to the handheld. The console
observes the resulting JOY Bus reply. Do not inject a second pad into the
occupied socket. ADR-0065 step 8 has landed since the original audit.
`crates/top-runtime/src/bench/input.rs:363-396,733-758,994-1041,1068-1098`
covers player routing, declared devices, legacy pads and per-seat light
probes. Reuse it and test both routes across a save and a movie replay.

### Work after the first consumer is scheduled

The gap numbers below refer to ADR-0040 §9.3. The first two steps use
synthetic seats only. The existing active two-screen mode must keep working.

1. **G1–G3 · Scheduling and files.** Replace the equal-clock gate and
   shared-tick arithmetic in `crates/top-workbench/src/bench/linked.rs:163-209,321-367,417-424,548-600,696-730`.
   Keep the equal-grid tests unchanged. Run both ratios in §3.1 with split
   and uninterrupted turns, reversed work order, lockstep and speculation.
   Compare each seat hash, cable record, log and confirmed outputs at every
   cut. Include the §3.2 boundary and latency mutants, same-end collisions,
   two cables arriving together, near-horizon refusal and a hold with a
   third seat running. Save with a byte in flight, reload and verify its
   single arrival. Extend `crates/top-workbench/src/tests/cable.rs:482-513,570-594,774-835`.
2. **G4, G6, G7 · Runtime.** Pass fittings to `Bench::power_on_with` from
   `crates/top-runtime/src/bench/stage.rs:409-438`. The current `FieldSeat`
   refuses `Until` and inherits the empty connector lookup
   (`crates/top-runtime/src/bench/seat.rs:369-428`,
   `crates/top-workbench/src/seat.rs:196-199`). Add an optional session
   adapter for sub-field bounds, timed drives, receive queues and checkpoints.
   Follow `crates/top-runtime/src/bench/gb_phone.rs:84-107,118-164,203-230`
   for the stepping pattern. That example lacks a movie manifest. Exercise
   the stage's component flush and history path at slice cuts
   (`crates/top-runtime/src/bench/stage.rs:550-610`). Test a stop inside a
   byte, failed second-seat load, rewind then replay, swapped seat order,
   mismatched cable rate and an unrecorded outside end. Keep G8 disabled.
3. **G5a · Pocket.** Coordinate #310 and #1194. The disconnected serial
   model currently queues a flag and tracks TX time without retaining a
   peer payload (`crates/top-core/src/ngp/mcu/serial.rs:2-25,69-112`).
   Add the shared endpoint and the loopback in §2. Verify ordered RX/TX,
   CTS stall and release, overrun and interrupt timing. The Pocket permits
   positional states mid-field but restricts file saves to field cuts.
   The ordinary runtime checkpoint uses user or file saves. Provide a
   slice-safe checkpoint and distinguish private rollback from external
   load so rollback keeps the durable writer attached
   (`crates/top-session/src/ngp.rs:12-29`,
   `crates/top-runtime/src/session.rs:1059-1094`).
4. **G9–G10 · Desktop.** Test the existing player routing with the new
   fitting selector, status and component controls. Vary host pacing and
   blank one screen. The input log and both machines must still agree.
5. **G5b · When Dreamcast resumes.** The chip model exists. The board
   connector remains [BRD-09](dc/plan.md). Specify the serial word and
   timing in LINK-01, then fit NEOP-22020 in LINK-02. Test back-to-back
   frames, gaps, modem levels and the divider example in §1. Keep the
   owner's Dreamcast pause in force.
6. **G5c · GBA and GameCube.** The GBA header documents JOY Bus, but
   register reads still return idle pending [#648](https://github.com/Tower-of-Power/topemu/issues/648)
   (`crates/top-gba/src/sio.rs:1181-1185,1410-1414`). Start with a synthetic
   host and all four commands. Check byte order, status before and after
   reads, IRQ enables and a missing reply. A live DOL-011 pair also needs
   a GameCube machine and SI endpoint. No such family exists in this tree.

These steps leave the kernel scheduler and single-machine formats alone
for the bench law change. Hardware added later owns its own versioned state
and device specification. The existing unknowns linked above cover the
hardware questions from this audit.
