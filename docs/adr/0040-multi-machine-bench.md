<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0040 — Multi-machine bench

- Status: Proposed
- Date: 2026-12-22
- Deciders: owner, delegated to the architecture guardian
- Inputs: [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0003](0003-state-model.md),
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md),
  [ADR-0010](0010-island-threads.md), [ADR-0013](0013-debugger-stop-and-replay.md),
  [ADR-0014](0014-frontend-toolkit.md), [ADR-0031](0031-wide-timebase-and-video-spans.md),
  the owner's direction of 2026-12-22 (physical units, static composition
  inside one machine, dynamic composition at the multi-machine bench)
- Related: ADR-0041 (pluggable connections inside one Mega Drive tower,
  proposed in parallel). Its rule D6 is the boundary with this document: a
  bench cable ends on a port connector and never reaches inside a machine.

Every statement about today's code was read at commit `67ef0d9d3` and carries
a `file:line`. Statements that could not be checked are marked **UNVERIFIED**
and collected in §7. Nothing here was compiled or run. Every signature is a
sketch.

## 1. Context

### 1.1 What the owner asked for

Two (later N) independent systems running at the same time, shown side by
side, with controls that can be linked: one host controller feeding both
machines, mirrored or mapped. Later, cables between machines. The bench must
be deterministic. Breaking savestates is acceptable.

### 1.2 What exists today

The kernel runs exactly one machine per `System<C>`. The struct holds one
composition's machine and schedule (`crates/top-core/src/exec.rs:2931`). It
advances with `run_until` to an exclusive target
(`crates/top-core/src/exec.rs:2998`), reports its cut
(`crates/top-core/src/exec.rs:2977`) and saves, loads and hashes itself
(`crates/top-core/src/exec.rs:3279`, `:3286`, `:3295`). A `Time` is a domain
tag plus an edge count (`crates/top-time/src/lib.rs:96`); the 18 domain tags
are append-only (`crates/top-time/src/lib.rs:60`). The kernel has no generic
rate table between two families. Each composition names one reference domain
(`crates/top-core/src/exec.rs:338`, `:378`).

Three partial answers to "more than one console" exist.

**(1) Fused compositions.** One `Composition` holds N boards and the cable
and steps them in one loop. All share one clock domain and one state chunk.

| Composition | Evidence | Private chunk | Notes |
|---|---|---|---|
| `GgPair` | `crates/top-core/src/sms/pair.rs:111`, `:316` | `GGPR` (`:199`) | Two `SmsMachine` and a `Cable`; "At equal edges A is observed before B" (`:347`); one min-deadline loop (`:356`); the cable reaches a board as an injected `LinkPort` (`:400`, `crates/top-core/src/sms/bus.rs:311`); both seats need the same reset origin (`:237`) |
| `GbPair` | `crates/top-core/src/gb/pair.rs:1526`, `:1676` | `GBPR` (`:1540`) | Serial, infrared and printer are three separate domains (`:38`); one shared 2^24 Hz domain (`:53`) |
| `GbQuad` | `crates/top-core/src/gb/dmg07.rs:1676` | `GB4P` (`:1562`) | DMG-07 adapter; delivery step of one field (`:750`) |
| `GbaLink` | `crates/top-core/src/gba/link.rs:217` | `GBLK` (`:32`) | Up to four seats (`:31`); per-seat undo log (`:212`); refuses observed execution (`:226`) |
| `LynxLink` | `crates/top-core/src/lynx/link.rs:272`, `:651` | `LXLK` (`:455`) | Joins two to eight cold `System<Lynx>` (`:734`) |

The kernel knows the Game Gear pair by name: `ArbiterId::GgSeatA` and
`GgSeatB`, with `COUNT` derived from the latter
(`crates/top-core/src/exec.rs:322`, `:323`, `:327`), used by the SMS bus
(`crates/top-core/src/sms/bus.rs:770`, `:771`), and `HackId::GgLinkModel`
(`crates/top-bus/src/lib.rs:91`).

Every cable model already declares a propagation step of at least one tick:
Game Gear `GG_LINK_DELAY_MD_TICKS = 1` (`crates/top-sms/src/link.rs:91`,
"This delay is a scheduling convention", `:33`), Game Boy
`LINK_DELAY_TICKS = 1` (`crates/top-core/src/gb/pair.rs:793`), Lynx "take
effect on the wire at the next tick" (`crates/top-core/src/lynx/link.rs:5`).
The Game Gear cable is already a kernel-free unit with a small interface:
`deadline`, `levels`, `deliver`, `finish_tick`, `valid`
(`crates/top-sms/src/link.rs:529`, `:554`, `:562`, `:566`, `:579`, `:596`).
Only pins cross it (`crates/top-sms/src/link.rs:10`).

The fused form is exact and deterministic. Its costs: same family only, one
hand-written composition per link, a session per composition with a
composite picture and an audio-focus key
(`crates/top-session/src/gg_pair.rs:38`, `:55`, `:27`), no debugger on a
linked console (`crates/top-session/src/gg_pair.rs:381`), and family names
inside the generic runtime (`crates/top-runtime/src/session.rs:278`, `:282`,
`:457`, `:603`; `crates/top-runtime/src/driver.rs:251`, `:264`).

**(2) The compare view.** The desktop application can run a second complete
runtime beside the game (`apps/top-app/src/desktop/compare.rs:290`, `:555`),
of any system. Controllers are synchronised through gated providers
(`apps/top-app/src/desktop/compare.rs:112`). The inactive screen is muted and
each core is paced by its own timer (`apps/top-app/src/desktop/compare.rs:13`,
`:15`). It refuses shared files and linked sessions
(`apps/top-app/src/desktop/compare.rs:410`, `:442`). The interface already
has a two-screen model with per-screen commands
(`crates/top-ui/src/shell/compare.rs:70`, `:80`). The two runtimes are two
threads with two pacers, so the pair is not deterministic as a pair: there
is no joint savestate, rewind or replay, and no place for a cable.

**(3) Single-machine things that look like pairs.** `x32/pair.rs` is the
SH-2 pair inside one 32X (`crates/top-core/src/x32/pair.rs:2`). The Sega
add-on stacks and the Super Game Boy device
(`crates/top-core/src/gb/sgb.rs:900`) are one machine each. They belong to
ADR-0041 and are out of scope here.

The runtime is built around one machine: `Driver` owns one session, one
pacer, one audio path and one effect journal
(`crates/top-runtime/src/driver.rs:363`, `:369`, `:374`, `:386`, `:389`) and
`Runtime` owns one core thread (`crates/top-runtime/src/lib.rs:558`, `:564`).
ADR-0006 records "two machines in one process" as native-only
(`docs/adr/0006-frontend-core-contract-and-video-backends.md:242`).

### 1.3 Laws already in force that the bench must not bend

- Host events enter only at a cut and never before it; inside an instant
  they come first (`docs/adr/0002-timebase-and-scheduling.md:571`, `:598`).
- A run split at any bound is indistinguishable from one run
  (`docs/adr/0002-timebase-and-scheduling.md:976`, `:1563`). The order in
  which ready sources are taken is not observable (`:537`).
- A master waiting on a foreign clock takes the first edge of its own clock
  at or after it; the ratio between two crystals is configuration
  (`docs/adr/0002-timebase-and-scheduling.md:239`, `:213`).
- Host events are the only door into a machine; a movie records them in
  acceptance order (`docs/adr/0003-state-model.md:1073`, `:1084`). Edge
  effects carry their time, source and ordinal (`:1027`).
- One thread makes every call into a core
  (`docs/adr/0006-frontend-core-contract-and-video-backends.md:689`).
  Threads live in `top-runtime`; scheduling semantics do not
  (`docs/adr/0010-island-threads.md:64`).
- No wall-clock time, randomness or thread timing inside `top-core`
  (`AGENTS.md`).

## 2. Decision

### 2.1 Vocabulary

- **Bench**: the object that owns several running machines and decides whose
  turn it is. One bench is one deterministic timeline.
- **Seat**: one machine on the bench with its own session, options, media,
  saves, picture and sound. Seats are ordered; the index is identity.
- **Cable**: a unit that joins connectors of two or more seats. **Component**:
  a set of seats joined by cables. An unlinked seat is a component of one.
- **Bench instant**: an exact rational time since bench power-on (§2.3).
- **Turn**: one seat advancing. **Bench cut**: the state after a whole number
  of turns. The turn counter is the canonical coordinate of the timeline.

### 2.2 Where it lives

The bench is a layer above the kernel. `top-core` gains nothing: no registry,
no global clock, no bench type. The kernel-design rule that the kernel owns
no singleton scheduling state stays intact.

A new `no_std` crate, **`top-workbench`** (the name `top-bench` is taken by
`tools/top-bench`), holds the law and nothing else: bench instants, the seat
contract, the turn rule, the input router, the cable contract, the bench log
and the bench file. It depends on `top-time` and `top-host-api`. It never
names a family. `tools/arch_lint.py` gets a row for it beside the other
frontend-pure crates (`tools/arch_lint.py:155`).

`top-runtime` implements seats and owns threads, pacing, audio and saves.
`top-ui` draws. `apps/top-app` wires. Family crates supply cables.

### 2.3 Time law

Each seat `i` has an exact tick rate `n_i / d_i` ticks per second, already
exposed as `RuntimeSession::ticks_per_second_ratio`
(`crates/top-runtime/src/session.rs:305`), and an origin edge `o_i`: its cut
when the bench powered on. The bench instant of seat edge `e` is
`(e - o_i) * d_i / n_i` seconds.

- T1. Instants are compared exactly, by cross-multiplication with a widening
  product. No floating point, no rounding, no shared "bench tick".
- T2. Something due at instant `t` reaches seat `i` at the first edge of
  seat `i` at or after `t` (ceiling). This is ADR-0002's foreign-edge rule
  applied between machines.
- T3. Nominal rates and zero phase between consoles are **configuration** of
  the bench, as ADR-0002 already says of two crystals. A per-seat phase
  offset in ticks is part of the bench identity; its default is zero. Crystal
  tolerance and drift are not modelled.
- T4. Seats of one family joined by a cable have equal rates and aligned
  origins, so T2 is the identity and the law reduces to today's shared
  domain.

### 2.4 Seat contract

```rust
/// One machine on the bench. Kernel-free; implemented in `top-runtime`.
pub trait Seat {
    fn rate(&self) -> Ratio;                 // exact ticks per second
    fn cut(&self) -> Time;                   // own domain, own edge
    fn identity(&self) -> SeatIdentity;      // system, media, options, law
    /// Accept host events at the current cut (ADR-0002 §3.6).
    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError>;
    /// Advance. `Field` runs to the next field cut. `Until` is for cabled
    /// seats only and needs a seat that supports it.
    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome;
    fn checkpoint(&mut self) -> Result<SeatImage, StateError>;
    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError>;
    fn ports(&mut self) -> &mut [Box<dyn LinkEnd>]; // empty until §2.7
}

pub enum TurnBound { Field, Until(Time) }
pub enum TurnOutcome {
    Reached,              // at the bound, at a legal cut
    Yielded(Time),        // stopped early after driving a connector
    Stopped(StopReason),  // breakpoint, step, guest fault report
    Failed(SeatFault),
}
```

The first implementation, `FieldSeat`, wraps today's
`Box<dyn RuntimeSession>` and supports `TurnBound::Field` only. It uses
`cut`, `ticks_per_second_ratio`, `run_field` and `save_user`
(`crates/top-runtime/src/session.rs:300`, `:305`, `:287`, `:410`), all of
which exist. A seat of one is today's session; nothing in a family changes
for the first slice.

### 2.5 Turn rule

- S1. The seat with the lowest bench instant takes the next turn. A tie goes
  to the lowest seat index.
- S2. A turn of an unlinked seat is one field.
- S3. The host is sampled at most once per distinct bench instant. Seats that
  start a turn at the same instant see the same sample.
- S4. The order is chosen by the law, never by host timing. A pacer may delay
  a turn; it may not reorder one.

For unlinked seats the order is not observable in any seat's state. It fixes
the bench cut, the input log and the pacing. Seats of different field rates
have ragged cuts: after `n` turns each seat is at its own field boundary,
within one field of the others.

### 2.6 Linked controls

One input provider is polled for the bench. An `InputRouter` maps host
players to seats before each turn:

```rust
pub enum Route {
    Seat { seat: SeatIndex, port: u8 },               // ordinary
    Mirror { seats: Vec<(SeatIndex, u8)> },           // one pad, many seats
    Mapped { seat: SeatIndex, port: u8, map: PadMap },// rebinding per seat
}
```

Each seat still translates through its own system layout
(`crates/top-runtime/src/input.rs:96`). The router emits ordinary
`HostEvent`s (`crates/top-host-api/src/lib.rs:227`), which each seat stamps
at its own cut. Changing a route is a bench event and is logged like input.
This replaces the gated providers of the compare view for a locked bench.

### 2.7 Cables

A cable joins **connectors**. A connector is a typed port of one machine,
declared by the family and exposed by the seat as a `LinkEnd`. Inside the
machine it is the same connector ADR-0041 describes; the bench sees only its
pins or bytes.

- C1. **Receive is a host event.** A value arriving on a connector enters
  the machine as a timestamped host event on that connector, through the one
  door of ADR-0003 §10.
- C2. **Send is an edge effect.** A machine reports each change it drives on
  a connector as `(time, connector, value)`.
- C3. **The cable is a unit.** It lives in the kernel-free family crate, has
  serializable state and the shape the Game Gear cable already has
  (`deadline`, `deliver`, `finish_tick`). The bench drives it as
  `Box<dyn Cable>`. Stateful hubs (DMG-07) and media between consoles
  (infrared) are cables too.
- C4. **Latency is declared and at least one receiver tick.** A change driven
  at instant `t` is delivered at the first receiver edge at or after
  `t + L`. Today's models all have `L` of one tick.
- C5. **The law is lockstep at the latency.** The reference schedule never
  lets a seat of a component run beyond `min(peer frontier) + L`. Bit-level
  timing of a serial link is therefore defined exactly as in the fused
  models, by construction.
- C6. **Faster schedules must be indistinguishable.** Any other schedule is
  legal only if every seat's state hash equals the reference schedule's at
  every bench cut. The intended fast schedule is speculative: checkpoint a
  seat, run it ahead until it drives a connector or reaches the window end,
  run its peers to that frontier, and on a peer's earlier drive restore the
  checkpoint and replay to the delivery edge. `GbaLink` already rolls seats
  back inside the kernel (`crates/top-core/src/gba/link.rs:212`, `:445`).
- C7. **Cables are fitted at power-on.** Hot-plugging is a later decision and
  is hardware behaviour to research per connector.

Proof obligation for each migrated family: a differential test that runs the
bench schedule against the reference schedule and against the fused
composition while it exists, comparing per-seat state hashes at every field;
and mutants with `L` of zero and of two ticks that must fail.

### 2.8 Fate of today's compositions

| Today | Physically | Becomes | State and identity |
|---|---|---|---|
| `GgPair` | Two consoles and a Gear-to-Gear cable | Two `Sms` seats and a `top_sms::link::Cable` | `GGPR` is retired. Each seat is an ordinary single-console image. Cable state and pending deliveries move to a cable record of the bench file |
| `GbPair` serial | Two consoles and a link cable | Two `Gb` seats and a serial cable | `GBPR` is retired, as above |
| `GbPair` infrared | Two consoles facing each other | A second cable kind between the same seats | A cable record of its own |
| Game Boy Printer | One console and a peripheral | Content of the console's link connector, inside one machine (ADR-0041 vocabulary) | Stays in the machine image |
| `GbQuad` | Four consoles and a DMG-07 | Four seats and a stateful hub cable | `GB4P` is retired; hub state in the cable record |
| `GbaLink` | Two to four consoles and cables | Seats and a multi-drop cable | `GBLK` is retired |
| `LynxLink` | Two to eight consoles on ComLynx | Seats and a bus cable | `LXLK` is retired; seat-prefixed block paths are no longer needed |
| Neo Geo Pocket link (parked) | Two consoles and a cable | Born on the bench; no fused composition is written | n/a |
| `x32` SH-2 pair, `MdCd`, `S32xCd`, Mega LD, Super Game Boy | One machine | Unchanged; see ADR-0041 | Unchanged |

`ArbiterId::GgSeatA` and `GgSeatB` have no user once `GgPair` is deleted and
leave the kernel in the same change. `HackId::GgLinkModel` keeps its number;
the cable unit reports it. Migration is one family at a time, after the
split-screen slice and after linked controls, each behind the proof
obligation of §2.7 and a cost gate (§2.13). Until a family passes, its fused
composition stays and sits on the bench as **one seat with several
screens**, which is what its session already is. The rule that no new fused
composition is written for a link partner stands.

### 2.9 Stops, run-ahead, rewind, debugger

- A stop or a pause on one seat pauses the bench. Unlinked peers are at most
  one field ahead; cabled peers are aligned to the latency.
- A seat fault pauses the bench and reports. Removing or resetting a seat is
  a logged bench event.
- Run-ahead stays private to a seat and works unchanged for unlinked seats.
  It is refused on a cabled seat at first.
- Rewind is a bench operation: the ring holds bench cuts, each a tuple of
  per-seat captures (`crates/top-session/src/rewind.rs:20`). There is no
  per-seat rewind inside a locked bench.
- The debugger attaches to one seat through that seat's `probe()`
  (`crates/top-host-api/src/lib.rs:131`). A linked console thereby gains a
  debugger, which the fused sessions cannot offer.

### 2.10 State, identity, replay

- I1. **One bench file.** A versioned container holds the law revision, the
  turn counter, per-seat rates, origins and phase, the router, cable records
  and, per seat in order, that seat's ordinary user-state image, unmodified.
- I2. Loading is all or nothing: every seat is checkpointed first and
  restored on any failure.
- I3. A seat may be exported or imported as an ordinary single-machine state
  only while it is in a component of one.
- I4. **Bench identity** is a hash over the law revision, the ordered seat
  identities, the cables with their latencies, and the router. A bench file
  or movie loads only on an equal identity, as the pair manifest does today
  (`crates/top-core/src/sms/pair.rs:87`).
- I5. **The bench log** records `(turn, seat, HostEvent)` in acceptance order
  plus bench events. Replaying it from a bench cut reproduces every seat's
  state hash.
- I6. The first slice changes no existing state format. Retiring a fused
  chunk is an announced break per family. The bench container's layout is
  frozen by a golden test from its first version and follows the append-only
  rule after that.

### 2.11 Host side

- A `BenchDriver` is added beside `Driver` in `top-runtime`. `Driver` is not
  rewritten; whether it becomes a bench of one is decided after the bench
  has shipped. Each seat keeps its own frame mailbox, PCM queue, effect
  journal and save workers.
- Pacing follows the bench instant. The first slice uses timer pacing and
  newest-frame-wins for every seat, as the compare view does.
- Audio: each seat is resampled to the device rate. `Focus` (default) plays
  one seat; `Mix` sums seats with a gain and a pan each. Synthesis is never
  skipped, so the choice cannot change guest state.
- Settings: a seat's options stay that seat's. Bench-level settings (layout,
  routes, audio mode, phase) form a bench preset.
- Interface: the split layout reuses the two-screen drawing of the compare
  view. The compare view remains as the unlocked mode: two independent
  timelines. A locked bench is one timeline.
- The bench is native only. The libretro ABI cannot express it (ADR-0006).

### 2.12 Threads

The law is sequential. A thread may only change when a result becomes
available, never what it is.

- Stage 1: one bench thread takes every turn. ADR-0006 rule 1 holds as
  written.
- Stage 2: `top-runtime` may run turns of **different components** on
  worker threads, joined before the bench cut is published. Results are
  merged in law order, never in arrival order. A session is built on its
  core thread by a factory today and is not required to be `Send`
  (`crates/top-runtime/src/lib.rs:578`, `:584`), so the worker is resident:
  each component's seats are built on their worker and never leave it; the
  bench thread sends turn requests and waits. This stage ships behind a
  differential test with injected delays, in the manner of ADR-0010.
- Nothing in `top-core` or `top-workbench` spawns, parks or reads a clock.

### 2.13 Cost budget

The bench adds a comparison and a virtual call per turn; the target is under
one percent of a field. The real cost is the seats.

- Sequential: the sum of the seats' host seconds per emulated second must
  stay under one on a single core.
- Parallel: the maximum over components must.
- Estimate, not a measurement: the committed Mega Drive baseline is
  19,797,053,267 host instructions for three emulated seconds on the
  profiling host (`tools/md-bench-baseline.json`, workload `game`). At the
  0.096 ns per instruction of `docs/adr/0011-sh2-performance-baseline.md:34`
  that is about 0.63 host seconds per emulated second. Two such seats need
  stage 2 on that host; two light seats do not. Other families:
  **UNVERIFIED**.
- A cabled component may cost at most ten percent more than the fused
  composition it replaces on the same workload before the fused one is
  deleted. The number is a proposal for the guardian to set.
- `tools/top-bench` gains a bench mode so these are measured, not argued.

## 3. Alternatives

**A. Generalise the fused form** (`Pair<A, B>` or one composition per pair
in the kernel). Exact, static, fastest per tick. Rejected as the general
answer: one type per combination, no choice at run time, kernel knowledge of
families grows (`ArbiterId` already shows it), and it contradicts the
direction and the rule against new fused link compositions. It survives as
the fallback of §2.8 for a family whose cable fails the cost gate.

**B. Make the compare view deterministic and stop there** (a host-level bench
of whole sessions, one field per turn, no sub-field contract). The smallest
change and enough for split screen. Rejected as the end state: a cable needs
sub-field exchange, so link play would stay in fused compositions forever.
Its good part is kept: it is exactly the first slice of this decision.

**C. A bench layer with a kernel-free seat contract** (this decision). Split
screen ships on today's sessions; cables arrive later behind the same
contract with a law that pins them to the fused models' timing.

## 4. Migration

Each step is one small pull request with its checks. No step before 8
touches a family or the kernel.

1. This ADR. Check: `python3 tools/arch_lint.py`.
2. `top-workbench`: instants, `Seat`, turn rule, router, log, with synthetic
   seats of unequal rates. Checks: `cargo test -p top-workbench`,
   `python3 tools/arch_lint.py`, clippy for the crate.
3. Bench file and bench movie, golden bytes. Check:
   `cargo test -p top-workbench`.
4. `FieldSeat` and `BenchDriver` in `top-runtime`, headless, using
   `top-test-pattern` seats at two rates. A test injects host-clock jitter
   and requires equal state hashes. Check: `cargo test -p top-runtime bench`.
5. Split layout in `top-ui` and wiring in `apps/top-app`; router and audio
   focus controls. Checks: the interface gallery test and a frame dump.
6. Bench rewind and bench save slots. Check: `cargo test -p top-runtime bench`.
7. Bench mode in `tools/top-bench`; then parallel components behind the
   delay-injection test.
8. Cable contract, reference schedule and speculative schedule on synthetic
   seats, with the latency mutants. Check: `cargo test -p top-workbench`.
9. Game Gear pilot: link connector on the single console, `Until` turns,
   differential test against `GgPair`. Deleting `GgPair`, `GGPR` and the two
   arbiter ids is a separate, announced change.
10. Game Boy, Lynx and Game Boy Advance, one at a time, on the same recipe.

What the cable stage needs from the machine-extraction work: the link
connector as a unit in the kernel-free family crate, a single-console
machine that accepts an injected link end (the SMS board already does,
`crates/top-core/src/sms/bus.rs:311`), a session entry that runs to a `Time`
inside a field, and a cheap per-seat checkpoint. The first slice needs none
of these.

## 5. Consequences

- Split screen of any two systems becomes deterministic, saveable,
  rewindable and replayable without touching a family.
- One link mechanism replaces five hand-written compositions over time, and
  linked consoles gain a debugger.
- Savestates of linked sessions break once per migrated family.
- A new layer and crate to keep small. The bench must never learn a family's
  name; family code reaches it only as a boxed seat or cable.
- Risk: the speculative schedule may cost more than the fused loop. The cost
  gate and the fused fallback bound that risk.
- Risk: two bench-like modes (compare, locked) may confuse users. The
  interface presents one screen with a "lock time" switch.

## 6. Open questions for the owner

1. Does a stop on one machine freeze the other? Recommended: yes.
2. Keep the compare view beside the locked bench? Recommended: yes, as one
   screen with a switch.
3. Default sound: focus or mix? Recommended: focus, mix as an option.
4. Cable pilot: Game Gear or Neo Geo Pocket? Recommended: Game Gear, because
   a fused oracle exists to compare against.
5. Seats in the first interface: two or more? Recommended: two; the crate
   takes N.
6. Delete each fused pair once the bench equals it? Recommended: yes, per
   family, with the savestate break announced.

## 7. Unverified

- Nothing was compiled, run or measured for this document.
- The cost estimate of §2.13 combines two committed numbers taken on
  different dates; it is not a measurement of the current tree.
- Costs of every family other than the Mega Drive, the cost of a seat
  checkpoint per family, and the cost of the speculative schedule.
- Whether every session can run to a `Time` inside a field without a change
  to its family. `CoreSession::run_frame` runs to the next frame cut
  (`crates/top-host-api/src/lib.rs:97`); the kernel entry takes any target.
- Whether any session type is `Send`. The design does not need it (§2.12).
- Hot-plug behaviour of every link connector.
- Game Boy Advance multi-boot and wireless adapter timing under a bench
  cable were not examined.
- The exact layout of the bench container and whether it is expressed as a
  registered schema row.

## 8. References

- Kernel: `crates/top-core/src/exec.rs:317-331`, `:338`, `:378`, `:1405`,
  `:2931`, `:2977`, `:2998`, `:3279-3295`; `crates/top-core/src/access.rs:166`.
- Time: `crates/top-time/src/lib.rs:60`, `:96`.
- Fused compositions: `crates/top-core/src/sms/pair.rs`,
  `crates/top-core/src/gb/pair.rs`, `crates/top-core/src/gb/dmg07.rs`,
  `crates/top-core/src/gba/link.rs`, `crates/top-core/src/lynx/link.rs`.
- Cable unit: `crates/top-sms/src/link.rs:529-596`.
- Sessions: `crates/top-host-api/src/lib.rs:69`, `:97`, `:131`, `:227`;
  `crates/top-session/src/gg_pair.rs`; `crates/top-session/src/rewind.rs:20`.
- Runtime: `crates/top-runtime/src/session.rs:143`, `:287`, `:300`, `:305`,
  `:410`; `crates/top-runtime/src/driver.rs:363`;
  `crates/top-runtime/src/lib.rs:558`; `crates/top-runtime/src/input.rs:96`.
- Compare view: `apps/top-app/src/desktop/compare.rs`,
  `crates/top-ui/src/shell/compare.rs:70`, `:80`.
- Baseline: `tools/md-bench-baseline.json`.
