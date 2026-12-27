<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0040 — Multi-machine bench

- Status: Accepted. Amended by [ADR-0079](0079-mame-workbench-seat.md)
  on 2026-12-27 for unlinked external reference seats (§§2.4, 2.9–2.12).
  Amended by [ADR-0080](0080-tpb-workbench-seat.md) on 2026-12-27 for
  unlinked TPB1 native port reference seats (§§2.4, 2.9–2.12).
- Date: 2026-12-22
- Deciders: owner, delegated to the architecture guardian, who approved the
  design with amendments on 2026-12-22 (§6). Amended the same day: lining
  machines up (§2.9.1) and split sound (§2.11) are owner requirements; the
  router and the origin leave the bench identity (§2.10, I4). Amended on
  2026-12-23: early starts, the rule that lets stage 2 of §2.12 run seats on
  worker threads (§2.12.1). Note of 2026-12-24: machines that take up states
  right after power-on (§2.11.1). Amended on 2026-12-24 by
  [ADR-0065](0065-controls-pointers-and-vibration.md) §7: routes carry more than
  pads (§2.6), and by [ADR-0067](0067-keypads-and-keyboards.md) §8: how the host
  keyboard is shared (§2.6)
- Inputs: [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0003](0003-state-model.md),
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md),
  [ADR-0010](0010-island-threads.md), [ADR-0013](0013-debugger-stop-and-replay.md),
  [ADR-0014](0014-frontend-toolkit.md), [ADR-0031](0031-wide-timebase-and-video-spans.md),
  the owner's direction of 2026-12-22 (physical units, static composition
  inside one machine, dynamic composition at the multi-machine bench)
- Related: [ADR-0041](0041-pluggable-connections-mega-drive.md) (pluggable
  connections inside one Mega Drive tower, Accepted). Its rule D6 is the
  boundary with this document: a bench cable ends on an external connector
  of a unit and never reaches inside a machine
  (`docs/adr/0041-pluggable-connections-mega-drive.md:509-522`). [ADR-0042](0042-movie-container.md) (one movie container, Accepted) grows the bench movie of §2.10 to version 2 for every family and derives the seat digests of I4 from a manifest; version 1 keeps its row and fixture.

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
composition's machine and its boundary receipts
(`crates/top-core/src/exec.rs:2931`); the schedule tables come from the
composition. It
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
| `GbPair` | `crates/top-core/src/gb/pair.rs:1526`, `:1676` | `GBPR` (`:1540`) | Serial, infrared and printer are three separate domains (`:37-52`); one shared 2^24 Hz domain (`:53-55`); wire latency of one tick (`:309`, `:793`); the fused session cuts on a fixed 280,896-tick grid anchored at cold boot, not on either seat's picture (`:353`, `:792`) |
| `GbQuad` | `crates/top-core/src/gb/dmg07.rs:1676` | `GB4P` (`:1562`) | DMG-07 adapter; the same one-tick wire latency (`:513`, `:748`, `:1117`); `QUAD_DELIVERY_TICKS` is the fused session's slice, not a wire latency (`:491`, `:750`); cable ports can be attached and detached while running (`:785`, `:1023`) |
| `GbaLink` | `crates/top-core/src/gba/link.rs:217` | `GBLK` (`:32`) | Up to four seats (`:31`); the wires are resolved on the **same edge**, in several phases (`:277`, `:311`, `:557`); seats run ahead only while no seat stores to an I/O register and fall back otherwise (`:442-445`, undo log `:212`); refuses observed execution (`:226`); slice anchored to seat zero's field (`:770`) |
| `LynxLink` | `crates/top-core/src/lynx/link.rs:272`, `:651` | `LXLK` (`:455`) | Joins two to eight cold `System<Lynx>` with seat A as anchor (`:734`); drive changes reach the wire at the next tick (`:5`) |

The kernel knows the Game Gear pair by name: `ArbiterId::GgSeatA` and
`GgSeatB`, with `COUNT` derived from the latter
(`crates/top-core/src/exec.rs:322`, `:323`, `:327`), used by the SMS bus
(`crates/top-core/src/sms/bus.rs:770`, `:771`), and `HackId::GgLinkModel`
(`crates/top-bus/src/lib.rs:91`).

Four of the five models declare a wire latency of exactly one tick: Game
Gear `GG_LINK_DELAY_MD_TICKS = 1` (`crates/top-sms/src/link.rs:91`, "This
delay is a scheduling convention", `:33`), Game Boy pair and quad
`LINK_DELAY_TICKS = 1` (`crates/top-core/src/gb/pair.rs:793`,
`crates/top-core/src/gb/dmg07.rs:748`), Lynx "take effect on the wire at the
next tick" (`crates/top-core/src/lynx/link.rs:5`). The Game Boy Advance link
is the exception: it has no latency and resolves the shared wires inside one
edge (`crates/top-core/src/gba/link.rs:557`).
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

**(3) Single-machine things that look like pairs.** `x32/pair.rs` holds
the SH7604 masters of the X island of one 32X
(`crates/top-core/src/x32/pair.rs:2`). The Sega
add-on stacks and the Super Game Boy device
(`crates/top-core/src/gb/sgb.rs:900`) are one machine each. They belong to
ADR-0041 and are out of scope here.

The runtime is built around one machine: `Driver` owns one session, one
pacer, one audio path and one effect journal
(`crates/top-runtime/src/driver.rs:363`, `:369`, `:374`, `:386`, `:389`) and
`Runtime` owns one core thread (`crates/top-runtime/src/lib.rs:558`, `:564`).
ADR-0006 lists "Stop mid-frame, two machines in one process" as native
only, "Not expressible in the ABI"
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
  (`docs/adr/0010-island-threads.md:62-64`).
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
names a family. In `tools/arch_lint.py` it joins `PURE_FRONTEND` (`:155`)
and gets the entry `{top-time, top-host-api}` in `ALLOWED_WORKSPACE_DEPS`
(`:214`), which the lint enforces (`:842`): a dependency on the kernel or on
a family crate fails mechanically. That its source names no family is
enforced by review.

`top-runtime` implements seats and owns threads, pacing, audio and saves.
`top-ui` draws. `apps/top-app` wires. Family crates supply cables.

### 2.3 Time law

Each seat `i` has an exact tick rate `n_i / d_i` ticks per second, already
exposed as `RuntimeSession::ticks_per_second_ratio`
(`crates/top-runtime/src/session.rs:305`), and an anchor: one of its edges
`a_i` and the number `k_i` of its own ticks from bench power-on to that edge.
At power-on the anchor is the seat's cut and its phase (T3). It moves only by
the rules of §2.9.1. The bench instant of seat edge `e` is
`(e - a_i + k_i) * d_i / n_i` seconds.

- T1. Instants are compared exactly, by cross-multiplication. No floating
  point, no rounding, no shared "bench tick". Rates are reduced to lowest
  terms at power-on. `Ratio` is a pair of 64-bit numbers
  (`crates/top-host-api/src/av.rs:10`) and an edge is 64-bit, so the product
  `(e - a_a + k_a) * d_a * n_b` needs 192 bits: the comparison uses three 64-bit
  limbs. A test covers edges at the scale of the kernel's horizon.
- T2. Something due at instant `t` reaches seat `i` at the first edge of
  seat `i` at or after `t` (ceiling). This is ADR-0002's foreign-edge rule
  applied between machines.
- T3. Nominal rates and zero phase between consoles are **configuration** of
  the bench, as ADR-0002 already says of two crystals. A per-seat phase
  offset in ticks is part of the bench identity; its default is zero. Crystal
  tolerance and drift are not modelled.
- T4. Seats of one family joined by a cable have equal rates and aligned
  anchors, so T2 is the identity and the law reduces to today's shared
  domain. This is checked, not assumed: power-on asks each cable whether it
  accepts its seats' rates, anchors and phases and refuses the bench
  otherwise, as the fused pair refuses unequal reset origins today
  (`crates/top-core/src/sms/pair.rs:237`, `crates/top-sms/src/link.rs:596`).
- T5. **Declared limit of law revision 1.** Every cabled component has equal
  rates and phases, also across families. Power-on refuses anything else with
  a typed error that says "unequal clocks". This is a limit of this law, not
  a property of cables: it excludes a handheld cabled to a home console of
  another family, such as the Neo Geo Pocket to Dreamcast cable and the Game
  Boy Advance to GameCube cable. The reason is H4: a release moves a component
  by one count of ticks, which keeps only equal grids aligned. Lifting the
  limit needs a release rule for unequal grids and a new law revision.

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
    /// Arm a stop again that a taken-back run used up (C6).
    fn rearm(&mut self, stop: &StopReason);
    /// The link end with this connector name, which is opaque to the bench.
    /// `None` for a seat without it (§2.7).
    fn link_end(&mut self, name: ConnectorName) -> Option<&mut dyn LinkEnd>;
}

/// Chosen by the family; the bench only compares and stores it.
pub struct ConnectorName(pub [u8; 8]);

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
- S5. A component with cables takes its turn as a whole. To the turn rule it
  is one participant at the instant of its least advanced seat. Its turn
  ends on a fixed grid from the component's anchor at power-on, declared by
  the cable in ticks (the Game Boy pair's 280,896-tick slice today). The grid
  is no longer than one nominal field of its seats, because the bound is also
  the component's input sampling period (S3). A turn never waits for every
  seat to reach its own picture boundary, which can stall when one console
  has its display off (`crates/top-core/src/gb/pair.rs:350-353`).
  - There is no second bound. The fused Lynx ends a slice at the anchor
    seat's next field. That was a convenience of presentation: a picture
    reaches the host through its seat's sink when a field completes, not when
    a turn ends. The bound may not be observable in any seat's state (S6 and
    the reference schedule of C5).
  - Lynx therefore moves to such a grid in step 10 of §4. If its differential
    test shows that the grid changes a state hash, that is a defect of split
    invariance to report, not a reason for another bound. The Game Boy
    Advance stays fused (C8).
- S6. ADR-0002's split invariance holds inside each seat at any bound. At
  the bench it is claimed at bench cuts only: any way of grouping whole
  turns into host calls gives the same states.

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
The routes are state, not identity: the bench file stores and restores them.
This replaces the gated providers of the compare view for a locked bench.

*Note of 2026-12-24.* [ADR-0065](0065-controls-pointers-and-vibration.md) §7
amends this section: a route carries the host player and not a finished event,
and each seat maps that player's controls through its own declaration. `PadMap`
still acts on the pad ids. Step 8 of that ADR did it on 2026-12-25, without a
change to `Route` or to its bytes.

*Second note of 2026-12-24.* [ADR-0067](0067-keypads-and-keyboards.md) §8
amends this section for keys: the host keyboard belongs to the first host player
and follows that player's routes, each seat reads it through its own declaration,
and with two keypads the numeric keypad plays the second one, also when that is
another host player's. The code follows in step 9 of that ADR.

### 2.7 Cables

A cable joins **connectors**. A connector is an external connector of a
unit of one machine, declared by the family and exposed by the seat as a
`LinkEnd`. It need not be on the console: ADR-0041 D6 counts any connector
a plugged unit exposes to the outside, such as the telephone jack on the
XBAND cartridge, and names it by
`ConnectorPath { unit: Console | Slot(SlotPath) | Expansion, connector }`
(`docs/adr/0041-pluggable-connections-mega-drive.md:509-522`). The seat
lists its link ends under a `ConnectorName` that the family derives from
that path and that the bench treats as opaque: it compares it, stores it in
the bench identity and the bench file, and never interprets it. The bench
sees only the connector's pins or bytes.

- C1. **Receive is a host event.** A value arriving on a connector enters
  the machine as a timestamped host event on that connector, through the one
  door of ADR-0003 §10. It is admitted while the seat stands at a cut and is
  stamped at or after that cut, as ADR-0002 §3.6 rule 1 requires; C5
  guarantees no delivery is ever earlier than its receiver's cut. A seat
  that supports only `TurnBound::Field` cannot join a component with a
  cable.
- C2. **Send is an edge effect.** A machine reports each change it drives on
  a connector as `(time, connector, value)`.
- C3. **The cable is a unit.** It lives in the kernel-free family crate, has
  serializable state and the shape the Game Gear cable already has
  (`deadline`, `deliver`, `finish_tick`). The bench drives it as
  `Box<dyn Cable>`. Stateful hubs (DMG-07) and media between consoles
  (infrared) are cables too.
- C4. **Latency is declared by the cable and is at least one receiver
  tick.** A change driven at instant `t` is delivered at the first receiver
  edge at or after `t + L`. The Game Gear, Game Boy (pair and DMG-07) and
  Lynx models have `L` of one tick today (§1.2). A hub may add its own
  internal delays on top; they are cable state, not `L`.
- C5. **The law is lockstep at the latency.** The reference schedule never
  lets a seat of a component run beyond `min(peer frontier) + L`. For a
  model that already has a latency of `L`, bit-level timing of the link is
  therefore the fused model's, and the differential test below proves it
  per family rather than taking it on trust.
- C6. **Faster schedules must be indistinguishable.** Any other schedule is
  legal only if every seat's state hash and every cable record's hash equal
  the reference schedule's at every bench cut. The intended fast schedule
  is speculative: checkpoint a seat, run it ahead until it drives a
  connector or reaches the window end, run its peers to that frontier, and
  on a peer's earlier drive restore the checkpoint and replay to the
  delivery edge. `GbaLink` already rolls seats back inside the kernel
  (`crates/top-core/src/gba/link.rs:212`, `:445`). Nothing that a speculative
  turn emitted (picture, sound, effects, save requests) may reach the host
  before the speculation is confirmed, and a taken-back turn leaves no trace
  in any sink. `SeatSink::mark` and `take_back` serve this rule, and
  `Seat::rearm` keeps a one-shot stop that only a taken-back run met.
- C7. **Fitting or removing a cable is a bench event**, logged like input
  and applied at a bench cut. The first cable work supports power-on only.
  A family whose fused model already changes attachment while running
  (DMG-07, `crates/top-core/src/gb/dmg07.rs:785`, `:1023`) must reach
  parity before its fused form is deleted. Electrical behaviour of a live
  plug is hardware to research per connector.
- C8. **A same-edge wire is outside this law.** The Game Boy Advance link
  resolves shared wires with no latency, several times inside one edge
  (§1.2). No schedule with `L >= 1` reproduces that. It stays fused, as one
  seat with several screens, until one of two things is decided with
  evidence: a re-specified cable with a latency (one master cycle is the
  natural candidate), or a joint-edge
  mode in which the bench steps a component edge by edge. Neither is
  designed here. Whether such a latency is defensible against hardware
  evidence is recorded as
  [U-3400](../unknowns/U-3400-gba-link-wire-latency.md).
- C9. **An end outside the bench.** A cable end may be something that is not
  a seat: a modem line to a host service or to the network, a host-side
  device. Everything that arrives from outside the bench is a bench event,
  recorded in the bench log with its bench instant. A replay feeds the log
  and never the outside. A bench that has such an end and no record of it
  is declared not replayable, and says so. Nothing more is designed here;
  the rule gives the XBAND and later modem work a place to land.

Proof obligation for each migrated family: a differential test that runs the
bench schedule against the reference schedule and against the fused
composition while it exists, comparing every seat's state hash and the
cable record at every bench cut, on workloads that exercise the link's
interrupts and mid-byte cuts; and mutants with `L` one tick shorter and one
tick longer that must fail.

Bench-facing connectors, as today's code describes them:

| Family | Connector | What crosses | Evidence |
|---|---|---|---|
| Game Gear | EXT port | Seven pins, permuted by the cable; serial and parallel modes are the console's own | `crates/top-sms/src/link.rs:8-11` |
| Game Boy | Link socket | `SOUT`, `SIN`, `SCK` | `crates/top-core/src/gb/pair.rs:40-43` |
| Game Boy (CGB, HuC1, HuC3) | Infrared transceiver | Light level | `crates/top-core/src/gb/pair.rs:44-47` |
| Game Boy Advance | Link socket | `SC`, `SD`, `SI`, `SO` | `crates/top-core/src/gba/link.rs:4-6` |
| Lynx | ComLynx | One open-collector wire | `crates/top-core/src/lynx/link.rs:2-5` |
| Neo Geo Pocket | Link socket | Not modelled; only a link-sense bit exists | `crates/top-core/src/ngp/mod.rs:78` |
| Mega Drive | Console ports 1, 2 and EXT, and any connector a plugged unit exposes (the XBAND telephone jack, not modelled today) | No cable between two towers is designed here | `docs/adr/0041-pluggable-connections-mega-drive.md:509-522` |

### 2.8 Fate of today's compositions

| Today | Physically | Becomes | State and identity |
|---|---|---|---|
| `GgPair` | Two consoles and a Gear-to-Gear cable | Two `Sms` seats and a `top_sms::link::Cable` | `GGPR` is retired. Each seat is an ordinary single-console image. Cable state and pending deliveries move to a cable record of the bench file |
| `GbPair` serial | Two consoles and a link cable | Two `Gb` seats and a serial cable | `GBPR` is retired, as above |
| `GbPair` infrared | Two consoles facing each other | A second cable kind between the same seats | A cable record of its own |
| Game Boy Printer | One console and a peripheral | Content of the console's link connector, inside one machine (ADR-0041 vocabulary) | Stays in the machine image |
| `GbQuad` | Four consoles and a DMG-07 | Four seats and a stateful hub cable with live port attachment | `GB4P` is retired; hub state in the cable record |
| `GbaLink` | Two to four consoles and cables | **Stays fused for now** (C8): one seat with several screens | `GBLK` stays until C8 is decided |
| `LynxLink` | Two to eight consoles on ComLynx | Seats and a bus cable | `LXLK` is retired; seat-prefixed block paths are no longer needed |
| Neo Geo Pocket link (parked) | Two consoles and a cable | Born on the bench; no fused composition is written | n/a |
| `x32` master pair, `MdCd`, `S32xCd`, Mega LD, Super Game Boy | One machine | Unchanged; see ADR-0041 | Unchanged |

`ArbiterId::GgSeatA` and `GgSeatB` have no user once `GgPair` is deleted and
leave the kernel in the same change. `HackId::GgLinkModel` keeps its number;
the cable unit reports it. Migration is one family at a time, after the
split-screen slice and after linked controls, each behind the proof
obligation of §2.7 and a cost gate (§2.13). Until a family passes, its fused
composition stays and sits on the bench as **one seat with several
screens**, which is what its session already is. The rule that no new fused
composition is written for a link partner stands.

### 2.9 Stops, run-ahead, rewind, debugger

- A stop or a pause on one seat pauses the bench. Peers hold where they
  are; nothing is rolled back. Unlinked peers are at most one field ahead of
  the stopped seat, cabled peers within the cable latency. The paused state
  is therefore ragged, and the interface shows each seat's own instant.
  Resuming finishes the interrupted turn before the turn rule picks again.
- A bench save needs every seat able to encode at its cut. A native session
  saves only at the end of a complete field
  (`crates/top-runtime/src/session.rs:312`), so a bench stopped inside a
  field refuses a save until the turn is finished, as one session does
  today.
- A seat fault pauses the bench and reports. Removing or resetting a seat is
  a logged bench event.
- When a seat of a component fails, its peers run exactly as far as the failed
  seat's cut allows (C5), so where they stand does not depend on the schedule.
  The component's turn stays open. After the seat was reset the next step
  finishes that turn, and a save is refused until then. A cabled seat cannot
  be removed while cables are fitted at power-on only (C7).
- Run-ahead stays private to a seat and works unchanged for unlinked seats.
  It is refused on a cabled seat at first.
- Rewind is a bench operation: the ring holds bench cuts, each a tuple of
  per-seat captures (`crates/top-session/src/rewind.rs:20`). There is no
  per-seat rewind inside a locked bench. One seat alone can wait, run or take
  a saved state by the rules of §2.9.1.
- Integrity. The first version refuses every claim of the integrity mode
  (`Hardcore`, `Ranked`, `Verify`; ADR-0005 §10,
  `docs/adr/0005-presentation-enhancement-integrity.md:813-849`) and
  RetroAchievements Hardcore (ADR-0022 §5,
  `docs/adr/0022-retroachievements.md:135-137`) on a locked bench of more
  than one seat. The refusal is explicit, never silent. A bench of one seat
  is today's session and keeps them.
- The debugger attaches to one seat through that seat's `probe()`
  (`crates/top-host-api/src/lib.rs:131`). A linked console thereby gains a
  debugger, which the fused sessions cannot offer.

#### 2.9.1 Lining machines up

Owner requirement of 2026-12-22: two games side by side can be compared only
once the user has brought them to the same scene, which means letting one run
while the other waits. This happens inside the locked bench, without losing
the timeline, the log, rewind or replay.

- H1. A component can be **held**. A held component takes no turns; the
  others keep taking theirs by §2.5. Hold and release are bench events,
  logged with the turn counter like a change of route, so a replay holds and
  releases at the same places.
- H2. The unit is the component. Hold and release name it by the full list
  of its seats; any other list, such as one end of a cable, is refused with a
  typed error. An unlinked seat is a component of one. Holding the last
  running component is refused too: with nobody running there is no "now",
  and pausing the host does the same.
- H3. A held seat accepts no host event. An event for it is dropped and not
  logged. The bench reports which seats are held. The seat's picture stays
  and its sound is silent. Bench events still reach a held machine: a reset,
  a state loaded into it (H6), and the release of controls it loses to a
  change of route, which would stay pressed otherwise.
- H4. **"Now" is the least instant among the running components.** On release
  the component's `k` becomes the first tick of its own grid at or after now
  (T2), and never less than it was. A cabled component moves all its seats by
  the same count, so T4 still holds. Nobody else moves.
  - The wait is a whole number of the seat's own ticks. One counter per seat
    is enough, no denominators accumulate, and it overflows only where a
    bench without holds would.
  - The release instant is a function of the cuts and the anchors, hence of
    the log. The bench instant never goes back, which S3 and the pacer need.
  - A hold with no turn inside changes nothing, and the raggedness between
    running seats survives. Making all instants equal at a release was
    rejected for this reason: each release would give the seats that are
    ahead up to one field on the others. The held component may be the one
    that was due, standing behind everyone who runs; it stays there too. The
    bench therefore keeps the turn counter of each hold as state, beside the
    anchor, and the rule above applies only once a turn has completed.
  - The next turn goes to the seat that was due. If the released seat stands
    at exactly the same instant, S1 breaks the tie.
- H5. The anchor and the turn counter of a hold are state. They are in the
  bench file and a load restores them.
- H6. Everything else is made of these rules.
  - *Swap the side that runs*: release the other, then hold this one, at the
    same cut. One user action, two events.
  - *Advance this side one field while paused*: hold the others, take one
    turn, release the others, and stay paused. One user action. The release
    moves only the sides that waited, forward to now. The machine of a side
    that waited is still where it was, and it now stands beside the side that
    advanced.
  - *Fast-forward this side*: hold the others while it runs unpaced.
  - *Load a single-machine state into an unlinked seat* (I3): a logged bench
    event that carries the image. The seat's cut jumps, so its anchor becomes
    the new cut with the same `k`: its place on the bench does not change. A
    reset that moves the cut is treated the same way. If the seat refuses the
    state and cannot be put back, the bench stops for good, as in I2.
- H7. Removing the last running seat releases the held ones, with the removed
  seat's instant as now. A bench with seats always has one that runs.

### 2.10 State, identity, replay

- I1. **One bench file.** A versioned container holds the law revision, the
  turn counter, per-seat rates and phase, the router, cable records and, per
  seat in order, its anchor, whether it is held and that seat's ordinary
  user-state image, unmodified.
- I2. Loading is all or nothing: every seat is checkpointed first and
  restored on any failure. If a restore itself fails the bench stops and
  reports; it never runs on a mixture of old and new seats.
- I3. A seat may be exported or imported as an ordinary single-machine state
  only while it is in a component of one.
- I4. **Bench identity** is what a file cannot restore: the law revision,
  the ordered seat identities with each seat's rate, clock domain and
  configured phase, and the cables with their latencies. A bench file or movie
  loads only on an equal identity, as the pair manifest does today
  (`crates/top-core/src/sms/pair.rs:87`). The router and the anchors are
  state: the file stores and restores them, a movie carries them in its start,
  and every change is logged. The guardian decided this on 2026-12-22, so
  that changing a default route does not lock a user out of older saves.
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
- Audio: each seat is resampled to the device rate and has a gain and a pan.
  With two seats one **balance** control drives them (owner decision of
  2026-12-22):
  - Centre, the default, is *split*: the left seat on the left channel and
    the right seat on the right, each downmixed to mono.
  - Fully left is the left seat alone in its full stereo; fully right is the
    right seat alone in its full stereo.
  - In between it crossfades continuously: the favoured seat widens from its
    side to full stereo while the other one fades out on its own side.
  - Gains are ramped, never stepped, so no position and no move clicks.

  Sound that follows the focused seat may be offered as an option. Synthesis
  is never skipped, so the control cannot change guest state, the log or a
  hash. Its position is part of the bench preset, not of the identity.
- Settings: a seat's options stay that seat's. Bench-level settings (layout,
  routes, balance, phase) form a bench preset.
- Interface: the split layout reuses the two-screen drawing of the compare
  view. The compare view remains as the unlocked mode: two independent
  timelines. A locked bench is one timeline. Each side has a "hold" control
  and, while the bench is paused, an "advance one field" control (§2.9.1). A
  held side shows that it is held.
- The bench is native only. The libretro ABI cannot express it (ADR-0006).

#### 2.11.1 Taking up states after power-on (note of 2026-12-24)

Locking time builds both machines again on the bench and loads into each the
state it had. Between the power-on and the answer to the last of these loads
the bench is *rejoining*, a published state of the host side:

- The caller names the seats that wait and says whether the bench runs
  afterwards, in the same request as the power-on. No turn, and no resume of
  the caller, can come between them.
- A command that moves, saves, loads, resets, holds, releases or routes to a
  machine is refused with a typed answer, and the handles of the seats refuse
  to run, input events and debugger edits. Nothing is queued: a load may fail,
  and a queued command would then act on the machine as it was powered on.
- The rewind history begins when the bench has rejoined, so it never leads
  back to the power-on.
- A pause is taken, and the bench then stays paused. It also stays paused when
  a load fails. That load, and a seat that closes, end the wait for that seat.
- The last load is answered before the bench goes on.
- The interface dims its controls from this state and keeps none of its own.

It is not state of the timeline: it is in no bench file, log or identity.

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
  bench thread sends turn requests and waits. ADR-0006 rule 1 still holds
  per core: the worker is the only caller of its seats. This stage ships
  behind its own test: random delays injected into worker turns, results
  merged strictly in law order, and every seat's state hash, the bench log
  and the published bench cuts required equal to the one-thread run.
- Nothing in `top-core` or `top-workbench` spawns, parks or reads a clock.

#### 2.12.1 Early starts (amendment of 2026-12-23)

Stage 2 needs an answer to one question first: when may a seat start a turn
before the turn ahead of it has been merged (#2078)? Without an early start
nothing runs side by side. The architecture guardian ordered the work on
2026-12-23; the one-thread measurement that step 7 of §4 asked for first was
not waited for and is still owed (§7). The whole of stage 2 stays off unless
the host asks for it.

**The law (`top-workbench`).**

- E1. **Who may start early.** When a turn begins at bench instant `t`, every
  other unlinked, running seat that stands at `t` may begin its own next turn
  at once. A cabled seat never does; its component takes its turn as a whole
  (S5).
- E2. **Why the order is already known.** Seats that stand at `t` take the
  next turns in index order (S1). Until the last of them has gone, no seat can
  stand before `t`, so every turn in between starts at `t` too, also the
  repeated turn of a seat that failed without progress and was reset. All of
  them use the one sample of `t` (S3), which the bench already holds. The
  controls of an early seat are therefore the same values that the one-thread
  order hands it later. Nothing is predicted and nothing is ever taken back.
- E3. **What an early start does.** The bench routes the sample of `t` to the
  seat, admits the events and calls `Seat::begin`. It keeps the accepted
  events and the refusals aside. When the order reaches the seat, the accepted
  events enter the log with the turn number of that moment, the refusals go
  into that turn's report, and `Seat::turn` returns the outcome. Turn numbers,
  log records, reports and the host's samples are those of the one-thread run,
  in the same order.
- E4. **Nothing early is heard.** What a begun turn emits (picture, sound,
  effects, save requests) reaches the seat's sink only inside `Seat::turn`,
  that is at the seat's place in the order.
- E5. **Changes wait.** While any seat is early the bench refuses host
  events, changes of route, holds, releases, resets, removals, imports, saves,
  cuts, loads and rewinds as it does inside a turn (`MidTurn`). The host
  finishes the turns that have begun and then applies the change, which the
  log records with the turn counter as always. One exception: a reset, removal
  or import that names the *faulted* seat is accepted, since it is the way out
  of the fault and reaches only a seat whose turn is over.
- E6. **A stop or a fault ahead of an early turn** (the second open point of
  #2078). The early turn stays unmerged and its seat is *early*
  (`Bench::is_early`): it may stand anywhere inside its field, ahead of the
  published cut, and must not be read, saved or debugged. The bench says which
  seats these are; the host answers a request for one of them with a typed
  refusal. After the stop was resumed, or the fault cleared, the order reaches
  the seat and its turn is merged. A checkpoint before every early turn, which
  would allow giving the turn back, was rejected: it costs one state per field
  at all times.
- E7. **Limit of this rule.** Seats start early only when they stand at the
  same instant: equal field rates and equal phases, which is two consoles of
  one television standard side by side. Seats of unequal rates meet rarely and
  run one after the other in between. Lifting this needs a lower bound on a
  seat's next field, so that the bench knows a later turn cannot be overtaken;
  it also needs the list of seats that are due at a later sample to be known
  before the turn ahead has ended. Both are open (§7).
- E8. **Replay is not concerned.** A replay feeds the log and takes turns one
  at a time. It reproduces a run made with early starts because that run's log
  is the one-thread log.

The law has no thread in it. `Seat::begin` has a default that does nothing, so
every existing seat runs its turn when asked, exactly as before. The law's own
tests compare a bench with early starts against the one-thread bench step by
step, with seats that run a begun turn at once and seats that run it only when
asked: the two ends of every possible arrival order.

**The threads (`top-runtime`).**

- R1. **Resident seats.** A seat that may start early is built by its factory
  on a worker thread and stays there until it is closed. The bench thread
  holds a handle that implements `Seat`. Every call is a message: the handle
  sends it and waits for the answer, except `begin`, which sends the turn and
  returns.
- R2. **The join point** is the handle's `turn`: it waits for the worker's
  answer and only then plays the recorded output into the sink (E4). The
  bench thread calls it at the seat's place in the order, so results are
  merged in law order whatever the arrival order was. No thread reads a clock
  to decide anything, and none is read at all inside `top-core`.
- R3. **The lowest seat of an instant** takes its turn while the bench thread
  waits for it; the bench thread does no emulation of its own in this mode.
  Two seats need two workers.
- R4. **One thread as an option, and for the debugger.** Early starts are off
  by default (`BenchOptions::early_starts`, `BenchCommand::SetEarlyStarts`).
  They are not used while the bench is paused or a debugger step is under
  way, so a step, an advance of one side and the end of an interrupted field
  take exactly one turn each. With early starts off a resident seat is called
  one turn at a time, which is the one-thread order on other threads.
- R4a. **The turns of one instant are one unit for the host.** The bench
  thread takes the turns that began together without pacing, pausing or
  applying a command between them. A pause, also the one that follows a stop
  at a field boundary, therefore takes effect behind the last of them, up to
  one turn per other seat later than on one thread; the timeline is the same
  and the log says where it stands. The bench rests with a seat early only in
  the two cases of E6: a stop inside a field and a fault. Changes that wait
  for the end of a turn then wait for the early seats too, except the one
  that clears the fault.
- R5. **The test of §2.12** runs resident seats with delays injected into the
  workers' turns and requires the state hash of every seat, the bench log and
  every report equal to the one-thread run.

Order of work: the law with this amendment; the resident seat with its test;
the option in `BenchOptions` and the bench thread taking an instant as a unit;
then the bench thread's own use of the seats (status, saves, rewind captures
and the debugger, about twenty direct reads) moves behind the handle, with a
tape for the picture, sound and effects of a real session. Until that last
step the option changes the order of work on one thread and nothing runs
side by side.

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
- Cost gate: a cabled component may cost at most ten percent more than the
  fused composition it replaces on the same workload before the fused one
  is deleted. Exceeding it does not fall back automatically. The numbers go
  to the architecture guardian, who decides between optimising the
  schedule, raising the gate for that family, or keeping the fused form.
- `tools/top-bench` gains a bench mode so these are measured, not argued.

## 3. Alternatives

**A. Generalise the fused form** (`Pair<A, B>` or one composition per pair
in the kernel). Exact, static, fastest per tick. Rejected as the general
answer: one type per combination, no choice at run time, kernel knowledge of
families grows (`ArbiterId` already shows it), and it contradicts the
direction and the rule against new fused link compositions. It survives as
the form a family keeps if the guardian so decides after a failed cost gate
(§2.13).

**B. Make the compare view deterministic and stop there** (a host-level bench
of whole sessions, one field per turn, no sub-field contract). The smallest
change and enough for split screen. Rejected as the end state: a cable needs
sub-field exchange, so link play would stay in fused compositions forever.
Its good part is kept: it is exactly the first slice of this decision.

**C. A bench layer with a kernel-free seat contract** (this decision). Split
screen ships on today's sessions; cables arrive later behind the same
contract with a law that pins them to the fused models' timing.

## 4. Migration

Each step is one small pull request with its checks. No step before 9
touches a family or the kernel.

Ordering, set by the architecture guardian:

- Steps 2 and 3 start right after this ADR merges, in one implementation
  thread the guardian launches.
- Steps 4 to 6 start when pull request #2032 (consumer crates through the
  `top-systems` facade) is on `main`, in the same thread. Step 7 follows.
- Step 8 may run any time after step 2.
- Steps 9 and 10 wait until the family's machine has left the kernel (its
  ownership conversion is on `main`). The Game Gear pilot also waits until
  the kernel thread has no open pull request touching `ArbiterId`.
- Where the bench and step 8 of ADR-0041 touch the same `top-session` or
  `top-runtime` code, the bench merges first
  (`docs/adr/0041-pluggable-connections-mega-drive.md:679-681`).

1. This ADR. Check: `python3 tools/arch_lint.py`.
2. `top-workbench`: instants, `Seat`, turn rule, router, log, and hold and
   release (§2.9.1), with synthetic seats of unequal rates. Checks:
   `cargo test -p top-workbench`, `python3 tools/arch_lint.py`, clippy for
   the crate.
3. Bench file and bench movie, golden bytes. Check:
   `cargo test -p top-workbench`.
4. `FieldSeat` and `BenchDriver` in `top-runtime`, headless. The existing
   test fixture `ScriptedPattern` (`crates/top-runtime/src/tests.rs:70`) is a
   `RuntimeSession` over `top-test-pattern` with one fixed rate
   (`crates/top-test-pattern/src/lib.rs:28`); it gains a rate parameter so
   two seats can differ. A test injects host-clock jitter and requires equal
   state hashes. Check: `cargo test -p top-runtime bench`.
5. Split layout in `top-ui` and wiring in `apps/top-app`; router, balance,
   hold and advance controls. Checks: the interface gallery test and a frame
   dump.
6. Bench rewind and bench save slots. Check: `cargo test -p top-runtime bench`.
7. Bench mode in `tools/top-bench`; then parallel components behind the
   delay-injection test. The second half was deferred until the one-thread
   measurement exists (#2078); it was started on 2026-12-23 without it, off
   by default (§2.12.1). Checks: `cargo test -p top-workbench early`,
   `cargo test -p top-runtime resident`.
8. Cable contract, reference schedule and speculative schedule on synthetic
   seats, with the latency mutants. Check: `cargo test -p top-workbench`.
9. Game Gear pilot: link connector on the single console, `Until` turns,
   differential test against `GgPair`. Deleting `GgPair`, `GGPR` and the two
   arbiter ids is a separate, announced change.
10. Game Boy (pair, infrared, then DMG-07 with live attachment) and Lynx,
    one at a time, on the same recipe. Game Boy Advance waits for C8.

What the cable stage needs from the machine-extraction work: the link
connector as a unit in the kernel-free family crate, a single-console
machine that accepts an injected link end (the SMS board already does,
`crates/top-core/src/sms/bus.rs:311`), a session entry that runs to a `Time`
inside a field, and a cheap per-seat checkpoint. The first slice needs none
of these.

## 5. Consequences

- Split screen of any two systems becomes deterministic, saveable,
  rewindable and replayable without touching a family.
- One link mechanism replaces four of the five hand-written compositions
  over time, and those linked consoles gain a debugger. The Game Boy Advance
  link is the open case (C8).
- Savestates of linked sessions break once per migrated family.
- A new layer and crate to keep small. The bench must never learn a family's
  name; family code reaches it only as a boxed seat or cable.
- Risk: the speculative schedule may cost more than the fused loop. The cost
  gate and the decision it triggers (§2.13) bound that risk.
- Risk: two bench-like modes (compare, locked) may confuse users. The
  interface presents one screen with a "lock time" switch.

## 6. Decisions taken (the owner may override)

Taken on 2026-12-22 by the architecture guardian under the owner's standing
delegation.

1. A stop on one machine freezes the bench.
2. The compare view stays as the unlocked mode, behind one "lock time"
   switch on the same screen.
3. Sound is split by default, one machine on each side, with one balance
   control that isolates either (§2.11). Decided by the owner on 2026-12-22;
   it replaces the guardian's "focus by default, mix as an option".
4. The cable pilot is Game Gear, because a fused oracle exists to compare
   against.
5. The first interface shows two seats; the crate takes N.
6. Each fused pair is deleted once the bench equals it, per family, with the
   savestate break announced.
7. The cost gate is ten percent, with the procedure of §2.13.
8. Machines are lined up inside the locked bench by holding one side
   (§2.9.1). Required by the owner on 2026-12-22.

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
- Whether a Game Boy Advance cable with a latency of one master cycle is
  defensible against hardware evidence (C8, U-3400). Multi-boot and wireless adapter
  timing were not examined.
- How the integrity gate would treat a bench of several seats was not
  designed; the first version refuses (§2.9).
- Hub-internal delays of the DMG-07 beyond the wire latency were read only
  at `crates/top-core/src/gb/dmg07.rs:1295-1296`, not traced.
- The exact layout of the bench container and whether it is expressed as a
  registered schema row.
- §2.12.1 was written and merged during a run without builds: neither the law
  change nor its tests had been compiled when it was accepted. The one-thread
  cost of a bench, which decides whether stage 2 is worth its threads, was not
  measured. A lower bound on a seat's next field (E7) was not looked for in
  any family.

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

## 9. Law revision 2 (accepted design, not implemented)

- **Status:** Accepted as design on 2026-12-25 by the architecture guardian;
  **not implemented and not started**.
- **Basis:** [cross-system-link research](../research/cross-system-link.md),
  tracking [#1199](https://github.com/Tower-of-Power/topemu/issues/1199),
  [U-3401](../unknowns/U-3401-dol011-circuit-and-si-timeout.md),
  [U-3402](../unknowns/U-3402-ngp-dc-scif-gap-and-baud.md), and
  [U-1320](../unknowns/U-1320-ngp-inputs.md).
- Law revision 1 (§§1–8 above) stays **untouched** and remains in force until
  law revision 2 is implemented.

### 9.1 Options decided

- **Accepted — Option B (per-seat grid, cable on its own integer clock, exact
  `Instant` ordering, receiver-grid arrivals).** Reuses `Instant` (192-bit
  cross-multiplication) and `SeatClock::first_edge_at_or_after` already in
  `top-workbench`, with zero floating point and zero denominator growth.
- **Refused — Option A (common integer LCM `u64` tick).** `lcm(12.288 MHz,
  402.192 GHz)` is ~12.87 THz, overflowing `u64` in ~16.5 days; adding GBA
  (`6.291 GHz`) and GameCube (`486 MHz`) exceeds 10¹⁵ Hz (overflows in hours).
- **Refused — Option C (field-boundary byte queue).** Loses sub-field timing:
  cannot model mid-record gap abort sensitivity on NGP–Dreamcast or ~180 µs
  JOY Bus round trips on GBA–GameCube.

### 9.2 Normative contract

Law revision 2 lifts T5 (`UnequalClocks`) for cables whose seats run on
different clock grids while leaving every single-system crate, `top-time`, and
`top-core` unchanged:

1. **Clocks and signatures.**
   - Every seat stays on its own `top-time` domain and `u64` edge grid
     (`SeatClock`).
   - Each cable declares a fixed nominal clock rate `Cable::rate(&self) -> Ratio`,
     a latency `L: NonZeroU64` in **cable ticks**, and a slice period
     `slice: NonZeroU64` in **cable ticks** (`<= min(nominal field)` across
     attached seats).
   - `Cable::deadline(&self) -> Option<u64>` and
     `Cable::settle(&mut self, at: u64, driven: &[(u8, u64)], out: &mut Levels)`
     keep their integer `u64` signatures on the cable's clock grid.
   - `LinkEnd` keeps its `u64` value word (wide enough for packed UART
     `TX`/`RX`/`RTS`/`CTS`/sense/errors and packed JOY Bus
     command/data/direction/flags without allocation).
   - Boundary translation happens solely in `top-workbench::bench::linked`:
     - Seat drives at seat edge `e_i` map to `t = clock_i.instant(e_i)` and then
       to `cable_tick = cable_clock.first_tick(t)` (T2 ceiling).
     - `Cable::settle` outputs `(end_j, value)` due at `cable_tick + L`. Map
       once to receiver `j`'s own grid:
       `recv_edge_j = clock_j.first_edge_at_or_after(cable_clock.at_ticks(cable_tick + L))`.
       Store `Arrival { at: recv_edge_j, end, value }` in `CableState`.
     - The lockstep horizon `limit_instant` for a component whose least advanced
       seat stands at `front: Instant` is
       `cable_clock.at_ticks(cable_clock.first_tick(front) + L)`, clamped to
       `target_instant`, mapped per seat via `first_edge_at_or_after`.

2. **Latency predicate at `power_on_with`.**
   - Check the **period form** in exact rationals (wide integer
     cross-multiplication, no floating point) for every attached seat:
     `L / cable_rate >= 1 / min_seat_rate`, i.e.,
     `L * min_seat_rate.num * cable_rate.den >= cable_rate.num * min_seat_rate.den`.
   - Refuse the cable otherwise with a typed, named error
     (`CableError::InsufficientLatency`).
   - For a serial cable, `L` MUST represent a real bit or byte time, **never
     `1`**. (Example: `L = 1` tick at Dreamcast `MODULE_CLOCK = 49.875 MHz`,
     ~20.05 ns, is shorter than one NGP tick at `12.288 MHz`, ~81.38 ns, and
     fails the period check because `ceil(49.875 / 12.288) = 5`.)

3. **Arrival strictness.**
   - Every arrival scheduled for receiver `j` MUST be strictly ahead of
     **receiver `j`'s already-reached edge** (`recv_edge_j > receiver_done_edge`),
     not only ahead of the component minimum `front`. Any arrival that fails
     this check faults the turn with `SeatFault::Cable` (never silently drops
     or delivers late).
   - **Required test:** advance a fast seat exactly to `limit_instant` while a
     drive produces an arrival whose ceiling lands on that exact edge
     (`recv_edge_j == receiver_done_edge`), proving there is no off-by-one
     missed or late delivery.

4. **Cable-clock anchor.**
   - The cable clock's anchor is the **bench power-on instant (`Instant::ZERO`),
     phase `0`**.
   - The anchor (and `cable.rate`) is saved explicitly in the bench file so
     loading reconstructs `cable_clock` deterministically without inference.

5. **Horizon and `Option` handling.**
   - Any `None` returned by `SeatClock::first_tick` or
     `SeatClock::first_edge_at_or_after`, or checked arithmetic overflow when
     computing `cable_tick + L`, the slice target, or hold shifts, MUST return
     **`BenchError::Horizon`** (or `SeatFault::BadCut` inside an active turn /
     a `PowerOnError` variant at power-on) — **never** a wrap, truncation, or
     saturating clamp.

6. **Same-tick deduplication and cross-cable ordering.**
   - Before calling `Cable::settle`, the bench deduplicates multiple drives
     that map onto the same `(cable_tick, end)` using **last write wins**.
   - Deliveries arriving at a receiver on the same receiver edge across one or
     more cables are ordered deterministically by
     **`(instant, cable_index, end_index)`**.

7. **Equal-rate equivalence (required proof).**
   - When every attached seat has `seat.rate() == cable.rate()` and phase `0`,
     `first_tick` and `first_edge_at_or_after` are the identity and law revision
     2 MUST be **bit-identical** to law revision 1.
   - **Required proof test:** the existing equal-rate bench hash tests pass
     **unedited**.

8. **Hold and release (H4 for unequal grids).**
   - Replace the single shared `waited: u64` shift in `release_at` with per-seat
     `waited_i = clock_i.first_tick(now) - at_i.ticks()`.
   - Never advance `link.run` during a hold, so the cable never learns that its
     component waited.
   - A cable that cannot tolerate the `< 1`-tick re-alignment residual on
     release may refuse via `Cable::accepts_hold_alignment()` (default `true`
     for asynchronous cables).

9. **Bench file (`TOPB` v2) and identity.**
   - Bump `LAW_REVISION = 2`.
   - Append `BENCH_FILE_VERSION = 2` (and a new append-only row in
     `schemas/bench.lock`) carrying `cable.rate` (`numerator:u64`,
     `denominator:u64`), the cable-clock anchor (power-on instant, phase `0`),
     per-seat `(edge, ticks)` anchors, and receiver-grid `Arrival`s.
   - **`BENCH_FILE_VERSION = 1` continues to decode.**
   - `check_cables` compares seats of a component by `Instant` at their
     `(edge, ticks)` anchors rather than raw equal `ticks`.

10. **Run-ahead and `early_starts`.**
    - Per-seat run-ahead **stays refused** on cabled seats.
    - `early_starts` stays off for cabled seats.

### 9.3 First pair, gaps (G1–G10), and conditions to start

**First thing to build:** a **synthetic unequal-grid pair** in `top-workbench`
and `top-runtime` tests (no ROM/BIOS media), exercising the real reduced ratios
`32 : 1,047,375` (NGP/DC) and `131,072 : 10,125` (GBA/GC), split-vs-unbroken
determinism, `TOPB` v2 save/load, unequal-grid hold/release, slice-cut rewind,
lockstep-vs-speculative parity, latency mutants (`L - 1`, `L + 1`), and the
fast-seat-ahead boundary test of §9.2 item 3.

**Conditions to start (NOT started now):** no real cross-system pair currently
has both machines available — Dreamcast is paused by the owner, there is no
GameCube family, and the NGP link work is parked — and
`crates/top-workbench/src/bench/linked.rs` backs the owner's active two-machine
view. **Steps 2 and 3 start only when a first consumer is scheduled** (the NGP
SIO0 endpoint of #1194/#310, or Dreamcast resuming); the architecture guardian
opens that work then.

| Gap | Scope | What is missing | Closed by |
| --- | --- | --- | --- |
| G1 | Any cross-family cable | Equal-clock gate T5 (`CableError::UnequalClocks`, `crates/top-workbench/src/bench/linked.rs:193-199`) | Step 2 |
| G2 | Any cross-family cable | Single-integer cable clock (`crates/top-workbench/src/bench/linked.rs`, `crates/top-workbench/src/cable.rs`) | Step 2 |
| G3 | Any cross-family cable | Equal-place save validation & shared-`waited` hold/release (`crates/top-workbench/src/bench.rs:689-717`, `crates/top-workbench/src/bench/linked.rs:696-733`) | Step 2 |
| G4 | Any cross-family cable | `TurnBound::Until` + `LinkEnd` on `FieldSeat` / single-console sessions (`crates/top-runtime/src/bench/seat.rs:270-272`) | Per-family: Step 4 (NGP), Step 6 (DC), Step 7 (GBA/GC) |
| G5a | NGP–DC only (also #310) | NGP SIO0 black-box endpoint (#1194, `crates/top-core/src/ngp/mcu/serial.rs:2-3`) | Step 4 |
| G5b | NGP–DC only (paused) | Dreamcast SCIF board wiring (`BRD-09` on `top-dc` / `top-machine-dc`) | Step 6 |
| G5c | GBA–GC only | GameCube core + SI controller + GBA JOY Bus wire adapter (`crates/top-gba/src/sio.rs:183-212`) | Step 7 |
| G6 | Any cross-family cable | `BenchRuntime` calls `Bench::power_on` instead of `power_on_with` (`crates/top-runtime/src/bench/stage.rs:423`) | Step 3 |
| G7 | Any cross-family cable | Slice-cut rewind with `CableState` (`crates/top-runtime/src/bench/history.rs:60-150`) | Step 3 |
| G8 | Deferred / policy | Run-ahead and `early_starts` on cabled seats (stay refused in v1) | None in v1 |
| G9 | Non-pad pairs (e.g. GBA–GC) | Bench player-based routing for declared devices (ADR-0065 §7, step 8) | Step 5 |
| G10 | Any cross-family cable (desktop UX) | Cable selection, link status, and per-seat instant display (`apps/top-app/src/desktop/locked.rs`) | Step 5 |

**Order of work (once triggered):**

1. **(Done by this amendment)** Record law revision 2 in ADR-0040.
2. Synthetic unequal-grid pair and law revision 2 in `top-workbench` (`G1`–`G3`).
3. `BenchRuntime` cable mounting (`power_on_with`) and slice-cut rewind (`G6`–`G7`).
4. NGP SIO0 black-box endpoint (#1194, `G5a` + NGP's `G4`) with a synthetic `CableEnd::Outside` loopback.
5. ADR-0065 step 8 player routing (`G9`) and desktop cable selection/status (`G10`).
6. Once Dreamcast resumes: `BRD-09` (`G5b` + DC's `G4`) and the `NEOP-22020` cable unit (`LINK-02`).
7. Once a GameCube family exists: `DOL-011` JOY Bus cable unit (`G5c`).
8. Separate track: Super Game Boy / SGB2 (#820) stays ADR-0041 containment; SGB2's external port is an ordinary `DomainId::Gb` `LinkEnd`.
